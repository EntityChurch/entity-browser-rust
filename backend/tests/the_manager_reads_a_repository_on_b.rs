//! **The manager reads a repository B holds, live, as it reads any peer's** (`B-374`): B serves
//! `app/repos` and grants its manager the reads under `manager_grant::REPOS_ROOT`, so the window
//! reads the catalog, the history, a version's files and a file's bytes over the connection — and a
//! repository outside the root, or a stranger, is refused.
//!
//! The whole product road: `Backend::load` → `start_backend_peer` with the manager named → a
//! directory committed on B (`entity_sdk_repos::dir`, the `repo create` verb's op) → a real WebSocket
//! connection under enforcement → the SAME ops the Repositories window calls.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;

use entity_browser_backend::Backend;
use entity_local_files::BundleEntry;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_repos::records::{BranchName, CatalogRow, Repo, RepoId};
use entity_sdk_repos::{dir, live, read};

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn caller(seed: u8) -> Arc<PeerContext> {
    let p = PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("a peer builds");
    p.start_engines();
    Arc::new(p)
}

fn repo(id: &str, prefix: &str) -> Repo {
    Repo {
        id: RepoId::new(id).unwrap(),
        name: id.to_string(),
        description: None,
        prefix: prefix.into(),
        default_branch: BranchName::parse("main").unwrap(),
        readme: None,
        license: None,
        upstream: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_manager_reads_a_repository_on_b_live_and_only_under_the_root() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = caller(91);
    let stranger = caller(92);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("repos".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    let on_b = backend.peer_context_for_test(&b).expect("B runs");

    // A directory on B's disk, committed as the `repo create` verb commits it.
    let src = tmp.path().join("work");
    std::fs::create_dir_all(src.join("src")).unwrap();
    std::fs::write(src.join("Cargo.toml"), b"[package]\nname = \"demo\"\n").unwrap();
    std::fs::write(src.join("src/main.rs"), b"fn main() { println!(\"hi\"); }\n").unwrap();
    let demo = repo("demo", &format!("{}demo/", entity_browser_backend::manager_grant::REPOS_ROOT));
    let made = dir::create_from_dir(&on_b, &demo, &src, Some("first"), 1).await.expect("created on B");
    let outside = repo("outside", "elsewhere/outside/");
    let other = dir::create_from_dir(&on_b, &outside, &src, None, 2).await.expect("created on B");

    manager.connect_to(&field(&started, "ws_addr")).await.expect("the manager reaches B");
    let d = DispatchHandle::Direct(manager.clone());
    let records = live::source(&d, &b);

    let (_, rows) = read::catalog(&records).await.expect("the catalog reads").expect("a catalog");
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().any(|r| matches!(r, CatalogRow::Entry(e) if e.id == demo.id)));
    let got = read::repo(&records, &demo.id).await.unwrap().expect("the record");
    assert_eq!(read::head(&records, &b, &got).await.unwrap(), Some(made.committed.version));
    let log = read::log(&records, &b, &demo.id, None).await.unwrap().expect("a log");
    assert!(log.entries[0].commit.as_ref().is_some_and(|c| c.may_name_the_author()), "{:?}", log.entries);

    let files = live::fetch_version(&d, &b, &got, &made.committed.version).await.expect("the version arrives");
    assert_eq!(files.bundle, made.bundle, "the window names the bundle B committed");
    let BundleEntry::File { content, .. } = files.entries["src/main.rs"] else { panic!("a file") };
    let bytes = live::file_bytes(&d, &b, &got, "src/main.rs", None, &content).await.expect("the bytes arrive");
    assert_eq!(bytes, b"fn main() { println!(\"hi\"); }\n");

    // ⭐ REPOS Am. 9 (BR-15o-1/2): after a second version changes the file, the first version's
    // bytes are still read, at that version: the older side of a compare. ⛔ Red without
    // `get-version-request` in the manager's grant: the read falls back to the head, which binds
    // another blob, and nothing is served.
    std::fs::write(src.join("src/main.rs"), b"fn main() { println!(\"bye\"); }\n").unwrap();
    let second = dir::commit_dir(&on_b, &demo.id, &src, Some("second"), 3).await.expect("committed on B");
    assert_ne!(second.committed.version, made.committed.version);
    let older = live::file_bytes(&d, &b, &got, "src/main.rs", Some(&made.committed.version), &content)
        .await
        .expect("the first version's bytes, at the first version");
    assert_eq!(older, b"fn main() { println!(\"hi\"); }\n");

    // ⭐ A signature is fetched by its exact path (the log above named the author by it), and B's
    // signatures are never listed (arch `-20-g`). ⛔ Red without the exclude in `repos_entries`.
    let listed = entity_sdk_dispatch::remote_read::list_keys_at(&d, &b, &format!("/{b}/system/signature/")).await;
    assert!(
        matches!(listed, Err(entity_sdk_dispatch::remote_read::RemoteReadError::NotShared { .. })),
        "the manager listed B's signatures: {listed:?}"
    );

    // Outside the root: listed, and its files are not the manager's to read.
    let elsewhere = live::fetch_version(&d, &b, &outside, &other.committed.version).await;
    assert!(elsewhere.is_err(), "a repository outside REPOS_ROOT was read: {elsewhere:?}");

    // A stranger reads nothing, and is told it is refused, never that B has no repositories.
    stranger.connect_to(&field(&started, "ws_addr")).await.expect("the stranger reaches B");
    let s = DispatchHandle::Direct(stranger.clone());
    assert!(read::catalog(&live::source(&s, &b)).await.is_err(), "a stranger read B's catalog");
}
