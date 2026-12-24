//! ⭐ **A domain's peer builds a release, headless, and exits** (`B-407`; meta `-18-d` BR-18d-1, meta
//! `DESIGN-PUBLISHING-REPOSITORIES-AND-THE-KINDS-AFTER-THEM` §7.4 steps 1–4).
//!
//! The **builder** (`theentitysystem.org`) builds the **code host's** (`entitychurch.org`) published
//! version of a repository, as itself, so every output's `build-provenance` is signed by the domain
//! and publishing it is a copy. Four steps, each a part that already exists:
//!
//! 1. **The domain's peer, from the domain's one data directory**: its key at
//!    `{data}/publish/keypair` (what `publish` signs with) over its one store,
//!    `{data}/publish/repos/{peer}/store.db` (what `publish --repo` keeps). ⛔ Not a second store, and
//!    no listener: nothing here opens a port, so a static origin is the only thing that serves.
//! 2. **Keep the code host's repository on it, as the code host's** ([`keep_published`]; `B-408`):
//!    one pass of the repository keep kind (`entity_sdk_repos::kept`) over the code host's **static**
//!    origin, every body checked against the hash that named it. The code host's records are held
//!    at the code host's address, never re-signed and never a record of the domain's own (the
//!    operator, 12-18 (g): *"I'm not forking it"*). ⭐ A version entry is `{root, parents}` with no
//!    author in it, so the version built **is** the code host's version, by hash.
//! 3. **`build` of the record at the code host's address, as the host's own act**
//!    (`entity_sdk_builds_handler::build`, BUILD-FILE Am. 6 §15.2),
//!    walked by the supervisor this module installs ([`crate::builds::install`]) — the same as B's,
//!    images fetched by the host; the host holds the kept version as a bundle itself.
//! 4. **Follow the record to its end** ([`follow`]), and answer it: `ended` or `failed`.
//!
//! ⚠ **A snapshot, stated.** A pass keeps the head version, not its history: its parents are not
//! fetched (REPOS §4.2: a truncated history is honest, never presented as complete). A build needs
//! no more: it names the version. The location rule for the store is
//! `publisher_repos::default_root`'s in the app crate, restated here: one fact, two spellings, pinned
//! together by `the_store_is_publishs`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use entity_entity::Entity;
use entity_hash::Hash;
use entity_local_files::BundleEntry;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_builds_handler::StepState;
/// What [`run`] answers: the build's record as it ended.
pub use entity_sdk_builds_handler::{Started, State};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_port::fetch::BinSource;
use entity_sdk_repos::bundle::Content;
use entity_sdk_repos::records::{Repo, RepoId};

/// How often the record is read while the build walks. A cold image build takes minutes.
const FOLLOW_EVERY: Duration = Duration::from_secs(3);

/// What to build: `repo` as `author` publishes it at `origin`, at `version` (its default branch's
/// head when `None`).
#[derive(Debug, Clone)]
pub struct Ask {
    /// The domain's data directory (`PUBLISH_KEYS_ROOT/<domain>/`, `publish`'s `ENTITY_DATA_DIR`).
    pub data: PathBuf,
    /// The code host's static origin, e.g. `https://entitychurch.org`.
    pub origin: String,
    /// The code host's peer id: whose signed tree the origin serves.
    pub author: String,
    pub repo: RepoId,
    pub version: Option<Hash>,
    /// Where each step's log is written whatever the build came to ([`save_logs`]), and its delivered outputs as
    /// plain files when it ends ([`save_outputs`]).
    pub out: Option<PathBuf>,
    /// The build's scratch — its runs and image contexts — given with `--scratch`; else [`scratch_for`]'s
    /// default under the user's cache. ⛔ Never inside `data` (meta `-21-h` MB-18a-3: the domain's key
    /// directory holds keys and the store, not a multi-gigabyte build).
    pub scratch: Option<PathBuf>,
    /// ⭐ The steps asked (BUILD-FILE 17.4), `--steps=a,b`: those and every step they read; `None`, every step.
    pub steps: Option<Vec<String>>,
}

/// The words `entity-browser-node build` takes.
pub const USAGE: &str = "entity-browser-node build --origin=<code host's https origin> --author=<its peer id> \
--repo=<repository id> [--version=<its hex, as the Builds window shows it>] [--data=<the domain's data directory>, else ENTITY_DATA_DIR] [--out=<a directory for the outputs as files>] \
[--scratch=<the build's scratch, else ${XDG_CACHE_HOME:-~/.cache}/entity-publish/<domain>>] \
[--steps=<step,step: those and what they read, else every step>]";

impl Ask {
    /// `args` after the verb. Every flag is `--name=value`; an unknown one is refused, never ignored.
    pub fn parse(args: &[String]) -> Result<Ask, String> {
        let (mut data, mut origin, mut author, mut repo, mut version, mut out) = (None, None, None, None, None, None);
        let (mut scratch, mut steps) = (None, None);
        for a in args {
            let (k, v) = a.split_once('=').ok_or_else(|| format!("`{a}`: every flag is --name=value"))?;
            match k {
                "--data" => data = Some(PathBuf::from(v)),
                "--out" => out = Some(PathBuf::from(v)),
                "--scratch" => scratch = Some(PathBuf::from(v)),
                "--steps" => {
                    let names: Vec<String> = v.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
                    if names.is_empty() {
                        return Err("--steps names no step".into());
                    }
                    steps = Some(names)
                }
                "--origin" => origin = Some(v.trim_end_matches('/').to_string()),
                "--author" => author = Some(v.to_string()),
                "--repo" => repo = Some(RepoId::new(v).map_err(|e| format!("--repo `{v}`: {e}"))?),
                "--version" => version = Some(hash_from_hex(v).ok_or_else(|| format!("--version `{v}`: not a version's hex"))?),
                _ => return Err(format!("`{k}` is not a flag of build")),
            }
        }
        let data = data
            .or_else(|| std::env::var_os("ENTITY_DATA_DIR").map(PathBuf::from))
            .ok_or("no --data, and ENTITY_DATA_DIR is not set: which domain's directory?")?;
        Ok(Ask {
            data,
            origin: origin.ok_or("--origin is required")?,
            author: author.ok_or("--author is required")?,
            repo: repo.ok_or("--repo is required")?,
            version,
            out,
            scratch,
            steps,
        })
    }
}

/// ⭐ **Where a build's scratch goes** (MB-18a-3): `explicit` when given, else `{cache}/entity-publish/<domain>/`, the root
/// meta named (`-21-h`), `<domain>` being `data`'s own name (`PUBLISH_KEYS_ROOT/<domain>/`). Refused when it is inside
/// `data`, either way it was reached. `data` and `explicit` absolute.
fn scratch_for(data: &Path, explicit: Option<&Path>, cache: Option<&Path>) -> Result<PathBuf, String> {
    let at = match explicit {
        Some(p) => p.to_path_buf(),
        None => {
            let domain = data.file_name().ok_or_else(|| format!("{}: names no domain; give --scratch", data.display()))?;
            cache.ok_or("no cache directory (XDG_CACHE_HOME, HOME): give --scratch")?.join("entity-publish").join(domain)
        }
    };
    if at.starts_with(data) {
        return Err(format!(
            "the build's scratch {} is inside the domain's directory {}: give --scratch outside it",
            at.display(),
            data.display()
        ));
    }
    Ok(at)
}

/// A hash as [`Hash::to_hex`] writes it: the format byte and the digest.
fn hash_from_hex(s: &str) -> Option<Hash> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    Hash::from_bytes(&bytes?).ok()
}

/// The domain's store: `{data}/publish/repos/{peer}/`, the directory `publish --repo` keeps its
/// repositories in (`src/adapters/storage/publisher_repos.rs`, `default_root`).
fn store_dir(data: &Path, peer: &str) -> PathBuf {
    data.join("publish").join("repos").join(peer)
}

/// ⭐ **Build `ask` as the domain's peer, and answer the record as it ended.** `Err` is a refusal
/// before a build was started (no key, the version unreadable, no runner); a build that started
/// and failed is `Ok` with `State::Failed`, its `why` saying where.
pub async fn run(ask: &Ask, progress: &dyn Fn(&str)) -> Result<Started, String> {
    // ⛔ Absolute first: the runner's scratch lives under it, and podman refuses a relative mount
    // (`DOMAIN_DATA=.entity-publish-…` failed its probe so, 12-18 (g)).
    let data = std::path::absolute(&ask.data).map_err(|e| format!("{}: {e}", ask.data.display()))?;
    // ⛔ Load, never generate: a domain without its key is a refusal, not a new identity.
    let key_at = data.join("publish").join("keypair");
    let keypair = entity_crypto::Keypair::load_from_file(&key_at)
        .map_err(|e| format!("the domain's key at {}: {e}", key_at.display()))?;
    let me = keypair.peer_id().to_string();
    let dir = store_dir(&data, &me);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let ctx: Arc<PeerContext> = Arc::new(
        PeerContextBuilder::new()
            .keypair(keypair)
            .sqlite(dir.join("store.db"))
            .build()
            .map_err(|e| format!("the domain's store at {}: {e}", dir.display()))?,
    );
    ctx.start_engines();
    progress(&format!("the domain's peer {me}, store {}", dir.display()));

    // Absolute for the same podman reason as `data`, and outside it (MB-18a-3).
    let explicit = ask.scratch.as_deref().map(std::path::absolute).transpose().map_err(|e| format!("--scratch: {e}"))?;
    let scratch = scratch_for(&data, explicit.as_deref(), dirs::cache_dir().as_deref())?;
    std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    progress(&format!("the build's scratch {}", scratch.display()));
    let served =
        crate::builds::install(&ctx, None, scratch.join("workload-runs"), scratch.join("workload-images")).await?;

    let (repo, version) = keep_published(&ctx, ask, progress).await?;
    // ⚠ A domain that is its own code host (12-21: the builder IS the code host) builds its own
    // repository, and `build` holds only a kept one's version. `publish --repo` versions a directory
    // and holds nothing, so without this the step's input is *not held here* (measured 12-21 (p)).
    // Idempotent, so a kept repository's build is unchanged.
    crate::builds::hold_version(&ctx, &version).await?;
    let dispatch = DispatchHandle::Direct(ctx.clone());
    let (said, delivered) = hold_inputs(&ctx, &dispatch, &me, &ask.author, &repo, &version).await?;
    for line in said {
        progress(&line);
    }

    // Built here, from the copy held at the code host's address: `build` names the record's absolute
    // path, files the build under its `{H}`, and holds the version as a bundle itself (`B-408`; Am. 6).
    let key = entity_sdk_process::client::fresh_key("domain-build");
    let started =
        entity_sdk_builds_handler::build_steps(&dispatch, &me, &ask.author, &repo, &version, &key, ask.steps.as_deref())
            .await
        .map_err(|e| format!("build {} at {}: {e}", repo.id.as_str(), version.to_hex()))?;
    progress(&format!("build {} started: {} at {}", started.id, repo.id.as_str(), version.to_hex()));
    // ⭐ Each target's plan, by hash, before any step is followed (BUILD-FILE D4: the plan is computed with no
    // step run): the number another builder of this file at these pins computes too.
    for (target, plan) in &started.plans {
        let target = if target.is_empty() { "(the whole file)" } else { target.as_str() };
        progress(&format!("plan {target}: {}", plan.to_hex()));
    }
    let ended = follow(&dispatch, &me, started, progress).await?;
    for (target, at) in &ended.plan_runs {
        progress(&format!("plan run {}: {at}", if target.is_empty() { "(the whole file)" } else { target }));
    }
    // ⭐ Every step's log whatever the build came to (12-23 (h)): a failed release build wrote nothing here, so
    // the one file its operator needed, the failed step's console, was readable only through the store.
    if let Some(out) = &ask.out {
        for line in save_logs(&dispatch, &me, &ended, out).await? {
            progress(&line);
        }
        if ended.state == State::Ended {
            for line in save_outputs(&dispatch, &me, &ended, delivered.as_ref(), out).await? {
                progress(&line);
            }
        }
    }
    drop(served);
    Ok(ended)
}

/// ⭐ **Hold every further repository the build file names, as [`run`] holds the version built**
/// (meta `-22-b` BR-22b-1). `publish --repo` holds none of the domain's repositories, so a step
/// binding `[steps.*.inputs.core] repository = "entity-core-rust"` was refused *that bundle is not
/// held here* at its first step. Resolved by `prepare_of`, as the handler resolves them, so the
/// version held is the one the step is handed. Answers a line per input.
///
/// ⚠ `Prepared::others` is one source per mount NAME: two steps that bind one mount name to two
/// different repositories hold only the first. No build file of ours does.
///
/// ⭐ Answers too **the steps the file delivers** (`[deliver]`, BUILD-FILE D9), the ones whose outputs
/// [`save_outputs`] writes; `None` when it names none.
async fn hold_inputs(
    ctx: &Arc<PeerContext>,
    dispatch: &DispatchHandle,
    me: &str,
    publisher: &str,
    repo: &Repo,
    version: &Hash,
) -> Result<(Vec<String>, Option<BTreeSet<String>>), String> {
    let prepared = entity_sdk_repos::build::prepare_of(dispatch, me, publisher, repo, version)
        .await
        .map_err(|e| format!("build {} at {}: {e}", repo.id.as_str(), version.to_hex()))?;
    let delivered: BTreeSet<String> = prepared
        .plans()
        .map_err(|e| format!("the plans of {}: {e}", repo.id.as_str()))?
        .into_values()
        .filter_map(|p| p.deliver.map(|d| d.step))
        .collect();
    let mut said = Vec::new();
    for (mount, source) in prepared.others() {
        // ⭐ As the tree its pin hands (BUILD-FILE §3): over `paths`, a tree of its own, which no version is.
        crate::builds::hold_source(ctx, source).await?;
        said.push(format!(
            "held input `{mount}`: {} at {} as tree {}",
            source.repo.as_str(),
            source.version.to_hex(),
            source.bundle.to_hex()
        ));
    }
    Ok((said, (!delivered.is_empty()).then_some(delivered)))
}

/// **Each step's log at `{out}/logs/{step}.log`**, for a build that ended or failed: a step that never ran has
/// none. ⚠ Apart from the outputs (meta BR-18d-5): it is the step's console and the driver's own lines, and a
/// driver line can name a host path. Never in a publish until a leak gate read it.
async fn save_logs(dispatch: &DispatchHandle, me: &str, ended: &Started, out: &Path) -> Result<Vec<String>, String> {
    let mut said = Vec::new();
    for step in &ended.steps {
        let Some(run_at) = step.run.as_deref() else { continue };
        let run = entity_sdk_workload::client::read_run(dispatch, me, run_at).await.map_err(|e| format!("{run_at}: {e}"))?;
        let Some(log) = &run.log else { continue };
        let bytes = entity_sdk_builds_handler::run_bytes(dispatch, me, run_at, &run, log)
            .await
            .map_err(|e| format!("the log of step {}: {e:?}", step.step))?;
        let at = out.join("logs").join(format!("{}.log", step.step));
        write_file(&at, &bytes, false)?;
        said.push(format!("saved {} ({} bytes): the step's log, NOT for publishing unread", at.display(), bytes.len()));
    }
    Ok(said)
}

/// ⭐ **What an ended build delivers, as plain files under `out`** (meta BR-18d-3: the AppImage as
/// one file): the outputs of each step in `delivered` (`[deliver]`), or of every step when the file names
/// none. ⛔ Never every step's of a file that delivers: a release build's `image`, `deps` and
/// `deps-windows` are its build image and toolchains, 86,179 files written out for two downloads. `{out}/{step}/{output}/{path}`, or `{out}/{step}/{output}` for an output that is one
/// file, each beside a `.sha256` in `sha256sum`'s form; the logs are [`save_logs`]'s. Read through the run the host kept, as the
/// Builds window's Save reads it (`run_bytes`), so the file IS the output the `build-provenance`
/// attests, byte for byte. Answers a line per file.
async fn save_outputs(
    dispatch: &DispatchHandle,
    me: &str,
    ended: &Started,
    delivered: Option<&BTreeSet<String>>,
    out: &Path,
) -> Result<Vec<String>, String> {
    let mut said = Vec::new();
    for step in &ended.steps {
        let Some(run_at) = step.run.as_deref() else { continue };
        let run = entity_sdk_workload::client::read_run(dispatch, me, run_at).await.map_err(|e| format!("{run_at}: {e}"))?;
        if delivered.is_some_and(|d| !d.contains(&step.step)) {
            said.push(format!("step {}: delivers nothing, so its outputs stay in the store", step.step));
            continue;
        }
        for (name, output) in &run.outputs {
            let files = entity_sdk_workload::client::held_files(dispatch, me, output)
                .await
                .map_err(|e| format!("output {name}: {e}"))?
                .ok_or_else(|| format!("output {name} ({}) is not held here", output.to_hex()))?;
            for (rel, entry) in files {
                let BundleEntry::File { content, executable } = entry else { continue };
                let bytes = entity_sdk_builds_handler::run_bytes(dispatch, me, run_at, &run, &content)
                    .await
                    .map_err(|e| format!("output {name} {rel}: {e:?}"))?;
                let mut at = out.join(&step.step).join(name);
                if !rel.is_empty() {
                    at = at.join(&rel);
                }
                write_file(&at, &bytes, executable)?;
                let sum = Hash::sha256_over_bytes(&bytes);
                let digest: String = sum.digest().iter().map(|b| format!("{b:02x}")).collect();
                let file = at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut sum_at = at.clone().into_os_string();
                sum_at.push(".sha256");
                std::fs::write(&sum_at, format!("{digest}  {file}\n")).map_err(|e| format!("{}: {e}", at.display()))?;
                said.push(format!("saved {} ({} bytes, sha256 {digest})", at.display(), bytes.len()));
            }
            // ⭐ The link to the build behind this output (BLD-3, meta `-21-m` BR-21m-1): one per record about
            // it, a query for the domain's own address. The Builds window opens it at the run that made the
            // output, read from the domain's publication once its builds are published.
            let records = entity_sdk_workload::client::records_about(dispatch, me, output)
                .await
                .map_err(|e| format!("the records about output {name}: {e}"))?;
            if !records.is_empty() {
                let links: Vec<String> = records.iter().map(|r| build_link(&r.at)).collect();
                let at = out.join(&step.step).join(format!("{name}.build"));
                write_file(&at, format!("{}\n", links.join("\n")).as_bytes(), false)?;
                said.push(format!("saved {}: the build behind it, {}", at.display(), links.join(" ")));
            }
        }
    }
    Ok(said)
}

/// ⭐ **The `?open=` query that opens the build a `build-provenance` record at `at` attests**
/// (`/{builder}/app/builds/provenance/{P_hex}/{a_hex}`): its `entity+ref` address, one escaped query
/// value (a `+` left bare would be read as a space). A page prepends its own origin.
fn build_link(at: &str) -> String {
    let target = format!("entity+ref:/{at}");
    format!("?open={}", entity_sdk_records::percent::encode_component(&target))
}

fn write_file(at: &Path, bytes: &[u8], executable: bool) -> Result<(), String> {
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    Ok(())
}

/// ⭐ **Keep the code host's repository on `ctx`, as the code host's** (`B-408`; keeping §8.5): one
/// pass of the repository kind over the code host's **static** origin, every body checked against
/// its hash, its records held at the code host's address (`entity_sdk_repos::kept`). Never a record
/// of the domain's own: the operator, 12-18 (g), *"I'm not forking it … I'm just sharing what they
/// have, signed by them."* A `VERSION` other than the head has its bodies kept too. Answers the code
/// host's record and the version to build.
async fn keep_published(ctx: &Arc<PeerContext>, ask: &Ask, progress: &dyn Fn(&str)) -> Result<(Repo, Hash), String> {
    let http = entity_sdk_published::native::HttpBinSource::new()?;
    let bin: Rc<dyn BinSource> = Rc::new(http);
    let dispatch = DispatchHandle::Direct(ctx.clone());
    let leg = entity_sdk_repos::kept::Leg::Published { origin: ask.origin.clone(), bin: bin.clone() };
    let kept = entity_sdk_repos::kept::keep_current(&dispatch, &ask.author, &ask.repo, leg)
        .await
        .map_err(|e| format!("{} at {}: {e}", ask.repo.as_str(), ask.origin))?;
    progress(&format!(
        "kept {}/{} at {}, as theirs: head {} ({})",
        ask.author,
        ask.repo.as_str(),
        ask.origin,
        kept.version.to_hex(),
        if kept.changed { format!("{} bodies", kept.bodies) } else { "already held".into() }
    ));
    let version = match ask.version {
        Some(v) if v != kept.version => {
            let n = keep_version(&dispatch, bin.as_ref(), &ask.origin, &v).await?;
            progress(&format!("kept version {} from {}: {n} bodies", v.to_hex(), ask.origin));
            v
        }
        _ => kept.version,
    };
    Ok((kept.repo, version))
}

/// Every body of `version` from `origin` (its entry, trie, entries and each file's blob closure),
/// checked against its hash and kept: a version other than the head, which a pass does not hold.
async fn keep_version(dispatch: &DispatchHandle, bin: &dyn BinSource, origin: &str, version: &Hash) -> Result<usize, String> {
    let from = entity_sdk_repos::publish::Origin { bin, origin };
    let recording = Recording { inner: &from, seen: Default::default() };
    let files = entity_sdk_repos::bundle::version_files_in(&recording, version).await.map_err(|e| e.to_string())?;
    let mut entities = recording.seen.into_inner();
    for entry in files.entries.values() {
        if let BundleEntry::File { content, .. } = entry {
            let closure = entity_sdk_published::http::fetch_blob_closure(bin, origin, content)
                .await
                .map_err(|e| format!("blob {}: {e:?}", content.to_hex()))?;
            entities.extend(closure);
        }
    }
    let count = entities.len();
    for e in entities {
        dispatch.content_put_kept(e).await?;
    }
    Ok(count)
}

/// Every entity a reader loaded, in order: what [`entity_sdk_repos::bundle::version_files_in`] read
/// is exactly the version's own entities.
struct Recording<'a, C: Content> {
    inner: &'a C,
    seen: std::cell::RefCell<Vec<Entity>>,
}

impl<C: Content> Content for Recording<'_, C> {
    async fn load(&self, hash: Hash) -> Result<Option<Entity>, String> {
        let got = self.inner.load(hash).await?;
        if let Some(e) = &got {
            self.seen.borrow_mut().push(e.clone());
        }
        Ok(got)
    }
}

/// Read the record until it ends, saying each step as it moves.
async fn follow(dispatch: &DispatchHandle, me: &str, started: Started, progress: &dyn Fn(&str)) -> Result<Started, String> {
    let at = started.path(me);
    let mut said: Vec<(String, StepState)> = Vec::new();
    let mut last = started;
    loop {
        for s in &last.steps {
            if !said.iter().any(|(n, st)| n == &s.step && *st == s.state) {
                said.retain(|(n, _)| n != &s.step);
                said.push((s.step.clone(), s.state));
                let run = s.run.as_deref().map(|r| format!(" — {r}")).unwrap_or_default();
                progress(&format!("step {}: {:?}{run}", s.step, s.state));
            }
        }
        if last.state != State::Walking {
            return Ok(last);
        }
        tokio::time::sleep(FOLLOW_EVERY).await;
        match entity_sdk_builds_handler::read_started(dispatch, me, &at).await {
            Ok(Some(s)) => last = s,
            Ok(None) => return Err(format!("the build's record at {at} is gone")),
            Err(e) => progress(&format!("reading {at}: {e}; reading again")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One fact, two spellings: where `publish --repo` keeps the domain's repositories
    /// (`publisher_repos::default_root(data).join(peer)`), which this module opens as the domain's
    /// store. Red if either moves alone.
    /// BLD-3: the link a release prints reads back, through the page's own decoding, as the record's
    /// `entity+ref` address; its `+` is escaped, or a query reader would see a space.
    #[test]
    fn a_build_link_is_the_records_address_as_one_query_value() {
        let link = build_link("/2KPub/app/builds/provenance/00aa/00bb");
        let value = link.strip_prefix("?open=").expect("an open step");
        assert!(!value.contains('+') && !value.contains('/'), "{value}");
        assert_eq!(
            entity_sdk_records::percent::decode_lenient(value),
            "entity+ref://2KPub/app/builds/provenance/00aa/00bb"
        );
    }

    #[test]
    fn the_store_is_publishs() {
        let data = Path::new("/d");
        assert_eq!(store_dir(data, "P"), PathBuf::from("/d/publish/repos/P"));
    }

    /// MB-18a-3: the scratch is meta's root by the domain's name, or the flag's — never inside the domain's directory.
    #[test]
    fn the_scratch_is_outside_the_domains_directory() {
        let data = Path::new("/keys/theentitysystem.org");
        let cache = Some(Path::new("/home/u/.cache"));
        assert_eq!(
            scratch_for(data, None, cache).unwrap(),
            PathBuf::from("/home/u/.cache/entity-publish/theentitysystem.org")
        );
        assert_eq!(scratch_for(data, Some(Path::new("/big/s")), cache).unwrap(), PathBuf::from("/big/s"));
        assert!(scratch_for(data, Some(Path::new("/keys/theentitysystem.org/s")), cache).unwrap_err().contains("inside"));
        assert!(scratch_for(data, None, Some(Path::new("/keys/theentitysystem.org"))).is_err(), "a cache inside it too");
        assert!(scratch_for(data, None, None).unwrap_err().contains("--scratch"));
        let ok = Ask::parse(&args(&["--data=/d", "--origin=o", "--author=P", "--repo=r", "--scratch=/s"])).unwrap();
        assert_eq!(ok.scratch.as_deref(), Some(Path::new("/s")));
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn an_ask_names_all_three_and_a_flag_it_does_not_know_is_refused() {
        let ok = Ask::parse(&args(&["--data=/d", "--origin=https://e.org/", "--author=P", "--repo=entity-browser-rust", "--out=/o"])).unwrap();
        assert_eq!(ok.out.as_deref(), Some(Path::new("/o")));
        assert_eq!((ok.origin.as_str(), ok.author.as_str(), ok.repo.as_str()), ("https://e.org", "P", "entity-browser-rust"));
        assert!(ok.version.is_none());
        assert!(Ask::parse(&args(&["--data=/d", "--origin=o", "--author=P"])).unwrap_err().contains("--repo"));
        assert!(Ask::parse(&args(&["--data=/d", "--origin=o", "--author=P", "--repo=r", "--tag=v1"])).unwrap_err().contains("--tag"));
        assert!(Ask::parse(&args(&["--data=/d", "--origin=o", "--author=P", "--repo=r", "--version=zz"])).is_err());
        let v = Hash::compute("t", b"x");
        let ok = Ask::parse(&args(&["--data=/d", "--origin=o", "--author=P", "--repo=r", &format!("--version={}", v.to_hex())]));
        assert_eq!(ok.unwrap().version, Some(v));
        let base = ["--data=/d", "--origin=o", "--author=P", "--repo=r"];
        let steps = Ask::parse(&args(&[&base[..], &["--steps=windows,app"][..]].concat())).unwrap().steps;
        assert_eq!(steps, Some(vec!["windows".to_string(), "app".to_string()]));
        assert!(Ask::parse(&args(&[&base[..], &["--steps="][..]].concat())).unwrap_err().contains("no step"));
    }

    /// meta `-22-b` BR-22b-1: a build file that names a second repository has it held before the
    /// build starts, at the version `prepare_of` hands the step. ⛔ **Falsify** by dropping the
    /// `hold_inputs` call from [`run`]: meta measured `step deps: Failed — 404 content_not_found
    /// (input core: that bundle is not held here)`; here, `held_files` is `None`.
    #[tokio::test]
    async fn every_repository_a_build_file_names_is_held_before_it_starts() {
        use entity_sdk_repos::records::BranchName;
        let ctx = Arc::new(
            PeerContextBuilder::new().keypair(entity_crypto::Keypair::from_seed([7; 32])).build().expect("a peer"),
        );
        ctx.start_engines();
        let me = ctx.peer_id().to_string();
        let dispatch = DispatchHandle::Direct(ctx.clone());
        let tmp = tempfile::tempdir().expect("tmp");
        let repo = |id: &str| Repo {
            id: RepoId::new(id).unwrap(),
            name: id.into(),
            description: None,
            prefix: format!("{}{id}/", crate::manager_grant::REPOS_ROOT),
            default_branch: BranchName::parse("main").unwrap(),
            readme: None,
            license: None,
            upstream: None,
        };
        let write = |dir: &str, files: &[(&str, &str)]| {
            let at = tmp.path().join(dir);
            for (rel, body) in files {
                let f = at.join(rel);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, body).unwrap();
            }
            at
        };
        let core = repo("core-lib");
        let core_dir = write("core", &[("lib.rs", "pub fn core() {}\n")]);
        let core_made = entity_sdk_repos::dir::create_from_dir(&ctx, &core, &core_dir, None, 1).await.expect("core");
        let app = repo("app");
        let build = r#"
[steps.make]
command = ["sh", "/in/src/build.sh"]
[steps.make.environment.container]
oci = "sha256:790a10b1b100c07264a3b23ffc46ba54cd77e7a52a4c8c9ed462815e761d7703"
[steps.make.mounts.src]
dir = "in"
at = "/in/src"
[steps.make.mounts.core]
dir = "in"
at = "/in/core"
[steps.make.mounts.out]
dir = "out"
at = "/out"
[steps.make.inputs.core]
repository = "core-lib"
"#;
        let app_dir = write("app", &[("build.sh", "echo built\n"), (".entity/build.toml", build)]);
        let app_made = entity_sdk_repos::dir::create_from_dir(&ctx, &app, &app_dir, None, 2).await.expect("app");

        let held = || entity_sdk_workload::client::held_files(&dispatch, &me, &core_made.bundle);
        assert!(held().await.expect("reads").is_none(), "nothing holds the input before the build");
        let (said, delivered) = hold_inputs(&ctx, &dispatch, &me, &me, &app, &app_made.committed.version).await.expect("held");
        assert_eq!(delivered, None, "a file with no `[deliver]` saves every step's outputs");
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("`core`") && said[0].contains("core-lib"), "{said:?}");
        assert!(held().await.expect("reads").is_some(), "the input the step binds is held");
    }
}
