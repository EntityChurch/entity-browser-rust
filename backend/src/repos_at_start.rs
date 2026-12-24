//! ⭐ **Directories this host versions as repositories on B, at start** (`B-374`): what puts a
//! repository on B for the Repositories window to read before any verb on B can commit one.
//!
//! [`ENV`] names a directory whose every subdirectory is a source (`make tauri-apps-run
//! REPOS="<dir> …"` mounts each one there, read-only, under its own name). Each is kept in step with
//! B's repository of that name under [`crate::manager_grant::REPOS_ROOT`] by
//! `entity_sdk_repos::dir::sync_dir`: created when absent, a version when its files changed, and
//! nothing on a restart with nothing changed. The manager reads them by the grant B already gives it.
//!
//! **What is versioned is the directory as its git sees it** when it is a git checkout — the tracked
//! files and the untracked ones its `.gitignore` does not exclude (`git ls-files`), so a `target/`
//! is not lifted — else every file but [`SKIPPED`]. That set is staged under the data root
//! (`repos-stage/{id}`) and lifted from there, because a lift takes a directory as it is.
//!
//! ⛔ A host fact, never the window's: nothing here knows a window exists. Which directories B
//! versions is the environment B was started in, and nothing a caller can change.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use entity_sdk::PeerContext;
use entity_sdk_repos::dir::Synced;
use entity_sdk_repos::records::{BranchName, Repo, RepoId};

/// The directory of sources, one subdirectory each.
pub(crate) const ENV: &str = "ENTITY_BROWSER_REPOS";

/// Never versioned from a directory that is not a git checkout: what a build or a package manager
/// writes, and git's own.
pub(crate) const SKIPPED: &[&str] = &[".git", "target", "node_modules"];

/// **The repository id a source directory is versioned as**: its name lowercased, each run of
/// anything but `a-z0-9` one `-` (REPOS §2's pattern). `None` when nothing is left, or the id is
/// one REPOS reserves.
pub(crate) fn repo_id_for(name: &str) -> Option<RepoId> {
    let mut id = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    RepoId::parse(id.trim_end_matches('-')).ok()
}

/// The files `dir` holds as its git sees them, relative; `None` when it is not a checkout git can
/// read (no `.git`, a worktree whose main checkout is not mounted, no git).
fn as_git_sees_it(dir: &Path) -> Option<Vec<PathBuf>> {
    if !dir.join(".git").exists() {
        return None;
    }
    let out = std::process::Command::new("git")
        .args(["-c", "safe.directory=*", "-C"])
        .arg(dir)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(names_of(dir, &out.stdout))
}

/// The paths in `git ls-files -z` output. ⛔ **A path that is not UTF-8 is refused, and SAID** (go
/// `-15-c` G-15c-1): it cannot be an entity path (ECF is strict UTF-8), but left out silently the
/// version reads lossless while lacking it (FILE-BUNDLE §3.2).
fn names_of(dir: &Path, listed: &[u8]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in listed.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        match std::str::from_utf8(p) {
            Ok(name) => out.push(PathBuf::from(name)),
            Err(_) => log::warn!(
                "repos: {}: not versioned, its name is not UTF-8: {}",
                dir.display(),
                String::from_utf8_lossy(p)
            ),
        }
    }
    out
}

/// Every file under `dir` but [`SKIPPED`], relative.
fn walk(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(rel) = pending.pop() {
        for child in std::fs::read_dir(dir.join(&rel))? {
            let child = child?;
            let name = child.file_name();
            if SKIPPED.iter().any(|s| name == *s) {
                continue;
            }
            let child_rel = rel.join(&name);
            if child.file_type()?.is_dir() {
                pending.push(child_rel);
            } else {
                out.push(child_rel);
            }
        }
    }
    Ok(out)
}

/// **Copy what is versioned of `src` into `dest`**, emptied first: each file with its mode, each
/// link as written. A path listed and gone from the disk (deleted, not yet committed to git) is not
/// there to version. Returns how many were staged.
pub(crate) fn stage(src: &Path, dest: &Path) -> std::io::Result<usize> {
    let files = match as_git_sees_it(src) {
        Some(files) => files,
        None => walk(src)?,
    };
    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    std::fs::create_dir_all(dest)?;
    let mut staged = 0;
    for rel in files {
        let from = src.join(&rel);
        let to = dest.join(&rel);
        let Ok(meta) = std::fs::symlink_metadata(&from) else { continue };
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if meta.file_type().is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&from)?, &to)?;
        } else if meta.is_file() {
            std::fs::copy(&from, &to)?;
        } else {
            continue; // a submodule's directory, a socket: not a file to version
        }
        staged += 1;
    }
    Ok(staged)
}

/// Version every source under [`ENV`] on B, on a task of its own: a large tree takes a while to lift,
/// and B serves meanwhile. Each outcome is logged; nothing is refused, because a source that will
/// not version is no reason for B not to run.
pub(crate) fn spawn(ctx: Arc<PeerContext>) {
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
                Ok(Ok(n)) => n,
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
            match entity_sdk_repos::dir::sync_dir(&ctx, &repo, &dest, Some(&message), now).await {
                Ok(Synced::Created(c)) => {
                    log::info!("repos: {name}: created as {}, {count} files", repo.id.as_str());
                    for r in c.report {
                        log::warn!("repos: {name}: {r}");
                    }
                }
                Ok(Synced::Committed(c)) => log::info!(
                    "repos: {name}: a new version, {} bound, {} removed",
                    c.bound.bound,
                    c.bound.removed
                ),
                Ok(Synced::Unchanged { .. }) => log::info!("repos: {name}: unchanged, no version"),
                Err(e) => log::warn!("repos: {name}: not versioned: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_that_is_not_utf8_is_left_out_and_the_rest_kept() {
        let got = super::names_of(std::path::Path::new("x"), b"a.rs\0bad\xff.rs\0src/b.rs\0");
        assert_eq!(got, vec![std::path::PathBuf::from("a.rs"), std::path::PathBuf::from("src/b.rs")]);
    }

    use super::*;

    #[test]
    fn a_directory_name_becomes_an_id_the_pattern_admits() {
        let id = |s: &str| repo_id_for(s).map(|i| i.as_str().to_string());
        assert_eq!(id("entity-core-rust").as_deref(), Some("entity-core-rust"));
        assert_eq!(id("My_Notes.v2").as_deref(), Some("my-notes-v2"));
        assert_eq!(id("--x--").as_deref(), Some("x"));
        assert_eq!(id("___"), None, "nothing left");
        assert_eq!(id("catalog"), None, "reserved");
    }

    fn write(dir: &Path, rel: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, rel).unwrap();
    }

    fn staged(dest: &Path) -> Vec<String> {
        let mut out: Vec<String> = walk(dest).unwrap().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    /// Not a checkout: everything but what a build writes.
    #[test]
    fn a_plain_directory_is_staged_without_what_a_build_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dest) = (tmp.path().join("src"), tmp.path().join("dest"));
        for f in ["a.txt", "sub/b.txt", "target/debug/x", "node_modules/m/i.js"] {
            write(&src, f);
        }
        write(&dest, "stale.txt");
        assert_eq!(stage(&src, &dest).unwrap(), 2);
        assert_eq!(staged(&dest), ["a.txt", "sub/b.txt"], "and what was staged before is gone");
    }

    /// A checkout: as its git sees it, so what `.gitignore` excludes is not versioned and an
    /// untracked file it does not exclude is.
    #[test]
    fn a_checkout_is_staged_as_its_git_sees_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dest) = (tmp.path().join("src"), tmp.path().join("dest"));
        std::fs::create_dir_all(&src).unwrap();
        let git = std::process::Command::new("git").args(["init", "-q"]).current_dir(&src).status();
        assert!(git.is_ok_and(|s| s.success()), "git runs where B runs (the build image): this arm is measured");
        for f in ["a.txt", "build/out.bin", "new.txt"] {
            write(&src, f);
        }
        std::fs::write(src.join(".gitignore"), "build/\n").unwrap();
        assert_eq!(stage(&src, &dest).unwrap(), 3);
        assert_eq!(staged(&dest), [".gitignore", "a.txt", "new.txt"]);
    }
}
