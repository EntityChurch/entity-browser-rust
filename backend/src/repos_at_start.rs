//! ⭐ **Directories this host versions as repositories on B, at start** (`B-374`): what puts a
//! repository on B for the Repositories window to read before any verb on B can commit one.
//!
//! [`ENV`] names a directory whose every subdirectory is a source (`make tauri-apps-run
//! REPOS="<dir> …"` mounts each one there, read-only, under its own name). Each is kept in step with
//! B's repository of that name under [`crate::manager_grant::REPOS_ROOT`] by
//! `entity_sdk_repos::dir::sync_dir`: created when absent, a version when its files changed, and
//! nothing on a restart with nothing changed. The manager reads them by the grant B already gives it.
//!
//! **What is versioned is the directory as its git sees it** when it is a git checkout, else every
//! file but what a build writes: `entity_sdk_repos::dir::stage`, the same staging a publisher's
//! `--repo` uses, into the data root (`repos-stage/{id}`), lifted from there.
//!
//! ⛔ A host fact, never the window's: nothing here knows a window exists. Which directories B
//! versions is the environment B was started in, and nothing a caller can change.

use std::path::PathBuf;
use std::sync::Arc;

use entity_sdk::PeerContext;
use entity_sdk_repos::dir::{repo_id_for, stage, Synced};
use entity_sdk_repos::records::{BranchName, Repo};

/// The directory of sources, one subdirectory each.
pub(crate) const ENV: &str = "ENTITY_BROWSER_REPOS";

/// Version every source under [`ENV`] on B, on a task of its own: a large tree takes a while to lift,
/// and B serves meanwhile. Each outcome is logged; nothing is refused, because a source that will
/// not version is no reason for B not to run. With `hold`, B serves builds and each head is also held
/// as a bundle by its name, so a build may name it as an input (`crate::builds::hold_version`).
pub(crate) fn spawn(ctx: Arc<PeerContext>, hold: bool) {
    let Some(root) = std::env::var_os(ENV).map(PathBuf::from) else { return };
    let mut sources: Vec<PathBuf> = match std::fs::read_dir(&root) {
        Ok(entries) => entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect(),
        Err(e) => {
            log::warn!("repos: {ENV}={}: {e}", root.display());
            return;
        }
    };
    sources.sort();
    let stage_root = entity_sdk::peer_folders::data_root(None).join("repos-stage");
    tokio::spawn(async move {
        for src in sources {
            let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(id) = repo_id_for(&name) else {
                log::warn!("repos: {name}: no repository id can be made from this name");
                continue;
            };
            let dest = stage_root.join(id.as_str());
            let staging = (src.clone(), dest.clone());
            let staged = tokio::task::spawn_blocking(move || stage(&staging.0, &staging.1)).await;
            let count = match staged {
                Ok(Ok(staged)) => {
                    // ⛔ A name that is not UTF-8 is refused, and SAID (go `-15-c` G-15c-1).
                    for n in &staged.refused {
                        log::warn!("repos: {}: not versioned, its name is not UTF-8: {n}", src.display());
                    }
                    staged.files
                }
                Ok(Err(e)) => {
                    log::warn!("repos: {name}: not staged: {e}");
                    continue;
                }
                Err(e) => {
                    log::warn!("repos: {name}: staging stopped: {e}");
                    continue;
                }
            };
            let repo = Repo {
                prefix: format!("{}{}/", crate::manager_grant::REPOS_ROOT, id.as_str()),
                name: name.clone(),
                id,
                description: None,
                default_branch: BranchName::parse("main").expect("a branch name"),
                readme: None,
                license: None,
                upstream: None,
            };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let message = format!("{name}, as this host's directory held it at start");
            let head = match entity_sdk_repos::dir::sync_dir(&ctx, &repo, &dest, Some(&message), now).await {
                Ok(Synced::Created(c)) => {
                    log::info!("repos: {name}: created as {}, {count} files", repo.id.as_str());
                    for r in c.report {
                        log::warn!("repos: {name}: {r}");
                    }
                    Some(c.committed.version)
                }
                Ok(Synced::Committed(c)) => {
                    log::info!("repos: {name}: a new version, {} bound, {} removed", c.bound.bound, c.bound.removed);
                    Some(c.committed.version)
                }
                Ok(Synced::Unchanged { version, .. }) => {
                    log::info!("repos: {name}: unchanged, no version");
                    Some(version)
                }
                Err(e) => {
                    log::warn!("repos: {name}: not versioned: {e}");
                    None
                }
            };
            if let (true, Some(version)) = (hold, head) {
                match crate::builds::hold_version(&ctx, &version).await {
                    Ok(bundle) => log::info!("repos: {name}: its head is held for builds as {}", bundle.to_hex()),
                    Err(e) => log::warn!("repos: {name}: its head is not held for builds: {e}"),
                }
            }
        }
    });
}
