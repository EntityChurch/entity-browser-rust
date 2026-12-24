//! **Builds on B are served when its `config.toml` names a runner, and the manager may start one**
//! (arch `-15-q` BR-15q-1): `host/workload` is installed, the manager's grant admits its `apply`
//! over a real connection under enforcement (the refusal that comes back is the supervisor's, never
//! a capability denial), a stranger is denied, and a repository version B holds as a bundle is one
//! the manager may read as an input (§4.2 row 1).
//!
//! The whole product road: `Backend::load` → a runner named in the peer's `config.toml` →
//! `start_backend_peer` with the manager named → a WebSocket connection.
//!
//! ⛔ **Falsify** by dropping `crate::builds::grant_entries` from the manager grant (`Bridges`): the
//! manager's apply is then `403 capability_denied`, as the stranger's is.
//!
//! Its own test binary because it sets process-wide environment.

use std::collections::BTreeMap;
use std::sync::Arc;

use entity_browser_backend::Backend;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_dispatch::remote_read::{remote_execute, resource_opts};
use entity_sdk_repos::records::{BranchName, Repo, RepoId};

/// A reference in the form the driver takes, to an image no host holds: the probe cannot pass, so
/// every apply that reaches the supervisor is refused there, which is what the row needs to see.
const RUNNER: &str = "localhost/entity-browser-test-runner@sha256:0000000000000000000000000000000000000000000000000000000000000000";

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

/// `apply` at `/{b}/host/workload/{name}`, naming a description nobody holds: the status and the
/// error code that came back.
async fn apply(d: &DispatchHandle, b: &str, name: &str) -> (u32, String) {
    let description = entity_hash::Hash::compute("test/description", name.as_bytes());
    let params = entity_sdk_workload::apply_params(&description, "job", &BTreeMap::new(), name, None, None)
        .expect("params");
    match remote_execute(
        d,
        format!("entity://{b}/{}", entity_sdk_workload::PATTERN),
        entity_sdk_workload::OP_APPLY.to_string(),
        params,
        resource_opts(&format!("/{b}/{}/{name}", entity_sdk_workload::PATTERN)),
    )
    .await
    {
        Ok(r) => {
            let v: ciborium::Value = ciborium::from_reader(r.result.data.as_slice()).unwrap_or(ciborium::Value::Null);
            let code = v
                .as_map()
                .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("code")))
                .and_then(|(_, v)| v.as_text())
                .unwrap_or_default()
                .to_string();
            (r.status, code)
        }
        Err(e) => (0, e.to_string()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_runner_named_in_config_is_served_and_the_manager_alone_may_apply() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");
    std::env::remove_var("ENTITY_BROWSER_REPOS");

    let manager = caller(93);
    let stranger = caller(94);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("builds".into())).expect("create"), "peer_id");
    // The person names a runner in B's own folder.
    // `{data root}/peers/{name}/` (`entity_sdk::peer_folders`), the data root being `ENTITY_DATA_DIR`.
    let folder = std::fs::read_dir(tmp.path().join("peers").join("peers"))
        .expect("the data root")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.join(entity_sdk::peer_folders::CONFIG).is_file())
        .expect("B's folder");
    entity_sdk::peer_folders::update_config(&folder, |t| {
        t.insert("workload_runner".into(), entity_sdk::peer_folders::Value::String(RUNNER.into()));
    })
    .expect("config written");

    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    let on_b = backend.peer_context_for_test(&b).expect("B runs");

    // A version on B, held as a bundle by B's own act, as its start-up sync holds a head.
    let src = tmp.path().join("work");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("README.md"), b"# demo\n").unwrap();
    std::fs::write(src.join("build.sh"), b"echo built\n").unwrap();
    let demo = Repo {
        id: RepoId::new("demo").unwrap(),
        name: "demo".into(),
        description: None,
        prefix: format!("{}demo/", entity_browser_backend::manager_grant::REPOS_ROOT),
        default_branch: BranchName::parse("main").unwrap(),
        readme: None,
        license: None,
        upstream: None,
    };
    let made = entity_sdk_repos::dir::create_from_dir(&on_b, &demo, &src, None, 1).await.expect("created on B");
    let held = entity_browser_backend::builds::hold_version(&on_b, &made.committed.version).await.expect("held");
    assert_eq!(held, made.bundle, "§7: the version's bundle name is the one held");

    manager.connect_to(&field(&started, "ws_addr")).await.expect("the manager reaches B");
    stranger.connect_to(&field(&started, "ws_addr")).await.expect("the stranger reaches B");
    let (m, s) = (DispatchHandle::Direct(manager.clone()), DispatchHandle::Direct(stranger.clone()));

    // The manager's apply reaches the supervisor: refused there, because nothing names that
    // description, never for want of a grant.
    let (status, code) = apply(&m, &b, "first").await;
    assert_ne!(code, "capability_denied", "the manager is granted apply ({status} {code})");
    assert!((400..500).contains(&status) && status != 403, "the supervisor's refusal: {status} {code}");
    // A stranger is denied by dispatch.
    let (status, code) = apply(&s, &b, "theirs").await;
    assert!(status == 403 || code.contains("capability") || status == 0, "the stranger is denied: {status} {code}");

    // The held bundle is readable by the manager: a build may bind only what its caller could get.
    let tree = format!("/{b}/app/file-bundle/held/tree/{}/README.md", held.to_hex());
    let read = entity_sdk_dispatch::remote_read::read_entity_at(&m, &b, &tree).await.expect("the manager reads it");
    assert!(read.is_some(), "the held tree binds the version's files");
    let read = entity_sdk_dispatch::remote_read::read_entity_at(&s, &b, &tree).await;
    assert!(!matches!(read, Ok(Some(_))), "a stranger reads no held bundle: {read:?}");
}
