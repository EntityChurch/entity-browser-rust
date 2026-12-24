//! ⭐ **The publisher's repositories, kept between publishes** (`B-374`; `APP-CONVENTION-REPOS` §13.1,
//! §3.2.1): what `entity-browser publish --repo=…` versions and then publishes.
//!
//! A publish is otherwise a projection of a fresh peer, and a repository cannot be: a directory holds
//! only its files now, and a version made from it on a fresh peer has no parent, so a reader holding
//! the last published version is offered one that does not descend from it, which §3.2.1 says is
//! *different, not newer*. ⇒ each named directory is kept in step with a repository of the publisher's
//! own in a store beside the publisher's durable key (`{data root}/publish/repos/{peer}/store.db`, or
//! `--repo-store=<dir>`'s `{dir}/{peer}/`), by
//! `entity_sdk_repos::dir::sync_dir`: a version only when its files changed, its parent the last one.
//! What is published is `entity_sdk_repos::publish::plan` over that store, for the repositories named.
//!
//! ⛔ **Only what is named is published.** A static publication is public to anyone with the URL; a
//! repository the store holds and this publish did not name is in no part of it, and the publish that
//! leaves one out is the publisher's act (`--plan` names it).
//!
//! ⚠ **A commit message is published**, so it names the repository and never the host's path.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_repos::dir::{self, Synced};
use entity_sdk_repos::publish::{self, Publication};
use entity_sdk_repos::records::{BranchName, Repo, RepoId};

/// Where a published repository's files are versioned under the publisher, `src/{id}/`: the shell's
/// `repo create` default (§3.1.1 declares the prefix and names none).
fn prefix_of(id: &RepoId) -> String {
    format!("{}{}/", entity_shell::verbs::repo::DEFAULT_PREFIX, id.as_str())
}

/// One `--repo=` flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFlag {
    pub id: RepoId,
    pub dir: PathBuf,
    /// What the repository is called: the directory's name.
    pub name: String,
}

/// `--repo=<dir>`, the id made from the directory's name as B makes its own (`dir::repo_id_for`), or
/// `--repo=<id>=<dir>`.
pub fn parse_flag(raw: &str) -> Result<RepoFlag, String> {
    let (id, dir) = match raw.split_once('=') {
        Some((id, dir)) => (Some(id), dir),
        None => (None, raw),
    };
    let dir = PathBuf::from(dir);
    if !dir.is_dir() {
        return Err(format!("{}: not a directory", dir.display()));
    }
    let name = dir
        .canonicalize()
        .ok()
        .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let id = match id {
        Some(id) => RepoId::parse(id).map_err(|e| format!("{id}: {e}"))?,
        None => dir::repo_id_for(&name)
            .ok_or_else(|| format!("{}: no repository id can be made from its name; pass <id>=<dir>", dir.display()))?,
    };
    let name = if name.is_empty() { id.as_str().to_string() } else { name };
    Ok(RepoFlag { id, dir, name })
}

/// One `--builds=` flag: whose repository, and which. `<id>` is the publisher's own, `<peer>/<id>` one
/// it keeps (a domain building another's code, `B-407`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildsFlag {
    pub publisher: Option<String>,
    pub id: RepoId,
}

/// `--builds=<id>` or `--builds=<peer>/<id>`.
pub fn parse_builds_flag(raw: &str) -> Result<BuildsFlag, String> {
    let (publisher, id) = match raw.rsplit_once('/') {
        Some((p, id)) if !p.is_empty() && !p.contains('/') => (Some(p.to_string()), id),
        Some(_) => return Err(format!("{raw}: expected <repository id> or <peer>/<repository id>")),
        None => (None, raw),
    };
    let id = RepoId::parse(id).map_err(|e| format!("{raw}: {e}"))?;
    Ok(BuildsFlag { publisher, id })
}

/// What keeping the named repositories did, and what publishing them holds.
pub struct Kept {
    pub publication: Publication,
    /// The builds of each `--builds=` repository, from the same store (`B-407` BR-18d-2).
    pub builds: entity_sdk_builds_handler::publish::Publication,
    /// One line per repository, then each name its staging refused.
    pub report: Vec<String>,
}

/// Where publishers keep their repositories when `--repo-store` names nowhere: beside the durable key.
pub fn default_root(data_root: &Path) -> PathBuf {
    data_root.join("publish").join("repos")
}

/// **Keep each flag's directory in step with the publisher's repository of that id, then plan the
/// publication of exactly those** (`dir::sync_dir`, `publish::plan`). Refused on the first repository
/// that cannot be kept, so a publish never carries a repository at a version its directory is not.
pub fn keep_and_plan(
    keypair: &entity_crypto::Keypair,
    repos_root: &Path,
    flags: &[RepoFlag],
    builds: &[BuildsFlag],
    now_ms: u64,
) -> Result<Kept, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("a runtime for the repositories: {e}"))?;
    rt.block_on(async {
        let peer = keypair.peer_id().to_string();
        let store = repos_root.join(&peer);
        std::fs::create_dir_all(&store).map_err(|e| format!("{}: {e}", store.display()))?;
        let ctx: Arc<PeerContext> = Arc::new(
            PeerContextBuilder::new()
                .keypair(keypair.clone_inner())
                .sqlite(store.join("store.db"))
                .build()
                .map_err(|e| format!("the repositories' store at {}: {e}", store.display()))?,
        );
        ctx.start_engines();
        let mut report = Vec::new();
        for f in flags {
            let staged_at = store.join("stage").join(f.id.as_str());
            let (src, dest) = (f.dir.clone(), staged_at.clone());
            let staged = tokio::task::spawn_blocking(move || dir::stage(&src, &dest))
                .await
                .map_err(|e| format!("{}: staging stopped: {e}", f.dir.display()))?
                .map_err(|e| format!("{}: not staged: {e}", f.dir.display()))?;
            let repo = Repo {
                id: f.id.clone(),
                name: f.name.clone(),
                description: None,
                prefix: prefix_of(&f.id),
                default_branch: BranchName::parse("main").map_err(|e| e.to_string())?,
                readme: None,
                license: None,
                upstream: None,
            };
            let message = format!("{}, as its directory held it when published", f.name);
            let id = f.id.as_str();
            report.push(match dir::sync_dir(&ctx, &repo, &staged_at, Some(&message), now_ms)
                .await
                .map_err(|e| format!("{id}: not versioned: {e}"))?
            {
                Synced::Created(c) => format!("{id}: created, {} file(s), version {}", staged.files, short(&c.committed.version)),
                Synced::Committed(c) => format!(
                    "{id}: a new version {}, {} bound, {} removed",
                    short(&c.committed.version),
                    c.bound.bound,
                    c.bound.removed
                ),
                Synced::Unchanged { version, .. } => format!("{id}: unchanged since version {}", short(&version)),
            });
            report.extend(staged.refused.iter().map(|n| format!("{id}: ⚠ not versioned, its name is not UTF-8: {n}")));
        }
        let ids: Vec<RepoId> = flags.iter().map(|f| f.id.clone()).collect();
        let dispatch = DispatchHandle::Direct(ctx.clone());
        let publication = publish::plan(&dispatch, &ids)
            .await
            .map_err(|e| format!("the publication: {e}"))?;
        // `{H}` of each repository whose builds are named: its record, where this store holds it.
        let mut groups = Vec::new();
        let mut builds_named = Vec::new();
        for b in builds {
            let publisher = b.publisher.clone().unwrap_or_else(|| peer.clone());
            let named = format!("{publisher}/{}", b.id.as_str());
            let at = format!("/{publisher}/{}", entity_sdk_repos::records::repo_key(&b.id));
            let record = dispatch
                .load_at(&at)
                .await
                .map_err(|e| format!("--builds={named}: {e}"))?
                .ok_or_else(|| format!("--builds={named}: this store holds no such repository"))?;
            let repo = Repo::from_entity(&record).map_err(|e| format!("--builds={named}: {e}"))?;
            groups.push(entity_sdk_repos::kept::subject_of(&publisher, &repo));
            builds_named.push(named);
        }
        let builds = entity_sdk_builds_handler::publish::plan(&dispatch, &groups)
            .await
            .map_err(|e| format!("the builds: {e}"))?;
        for (g, b) in builds.groups.iter().zip(builds_named.iter()) {
            report.push(format!("builds of {b}: {} run(s), {} output(s) ({} by hash only), {} record(s)", g.runs, g.outputs, g.digest_only, g.records));
        }
        Ok(Kept { publication, builds, report })
    })
}

fn short(h: &entity_hash::Hash) -> String {
    h.to_hex().chars().take(12).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, bytes: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// One fact, two spellings: the domain's store, which `entity-browser-node build` opens as the
    /// domain's peer (`backend/src/domain_build.rs`, `store_dir`, pinned by `the_store_is_publishs`).
    #[test]
    fn the_domain_store_is_where_a_build_opens_it() {
        assert_eq!(default_root(Path::new("/d")).join("P"), PathBuf::from("/d/publish/repos/P"));
    }

    #[test]
    fn a_builds_flag_names_a_repository_and_optionally_whose() {
        let own = parse_builds_flag("entity-browser-rust").unwrap();
        assert_eq!((own.publisher, own.id.as_str()), (None, "entity-browser-rust"));
        let kept = parse_builds_flag("2KPub/demo").unwrap();
        assert_eq!((kept.publisher.as_deref(), kept.id.as_str()), (Some("2KPub"), "demo"));
        for bad in ["/demo", "a/b/demo", "Bad_Id", ""] {
            assert!(parse_builds_flag(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_flag_names_a_directory_and_optionally_its_id() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("My_Project");
        std::fs::create_dir_all(&src).unwrap();
        let f = parse_flag(src.to_str().unwrap()).unwrap();
        assert_eq!((f.id.as_str(), f.name.as_str()), ("my-project", "My_Project"));
        let f = parse_flag(&format!("demo={}", src.display())).unwrap();
        assert_eq!(f.id.as_str(), "demo");
        assert!(parse_flag(&format!("Bad_Id={}", src.display())).is_err(), "an id the pattern refuses");
        assert!(parse_flag(tmp.path().join("absent").to_str().unwrap()).is_err());
    }

    /// ⭐ The reason the store exists: a second publish of a changed directory publishes a version
    /// whose parent is the first, and a third with nothing changed makes no version. A repository the
    /// store holds and the publish did not name is not in it.
    #[test]
    fn a_republished_directory_descends_from_the_last_publish_and_an_unchanged_one_adds_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, src, other) = (tmp.path().join("data"), tmp.path().join("demo"), tmp.path().join("other"));
        write(&src, "README.md", b"# one\n");
        write(&other, "x.txt", b"x\n");
        let kp = entity_crypto::Keypair::from_seed([0x5a; 32]);
        let demo = parse_flag(src.to_str().unwrap()).unwrap();

        let both = [demo.clone(), parse_flag(other.to_str().unwrap()).unwrap()];
        let first = keep_and_plan(&kp, &root, &both, &[], 1_000).unwrap();
        let v1 = first.publication.repos[0].head;
        assert!(first.report[0].contains("created"), "{:?}", first.report);

        write(&src, "README.md", b"# two\n");
        let second = keep_and_plan(&kp, &root, std::slice::from_ref(&demo), &[], 2_000).unwrap();
        let published = &second.publication.repos;
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].versions, 2, "the history is the store's: {:?}", second.report);
        assert_ne!(published[0].head, v1);
        assert!(
            !second.publication.keyed.keys().any(|k| k.contains("/other/")),
            "a repository not named this time is not published"
        );

        let third = keep_and_plan(&kp, &root, std::slice::from_ref(&demo), &[], 3_000).unwrap();
        assert!(third.report[0].contains("unchanged"), "{:?}", third.report);
        assert_eq!(third.publication.repos[0].head, published[0].head);
    }
}
