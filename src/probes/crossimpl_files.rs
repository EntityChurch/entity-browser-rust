//! **`FILES-READ-THROUGH-THE-FOLDER` between two independent hosts** — `A-23b-3`,
//! FILES Amendment 5. Our reader against an `entity-workbench-go` host, over a
//! WebSocket it dials itself. `make crossimpl-files`.
//!
//! The host (`tools/crossimpl/files-host`, their shell's own substrate) holds two
//! folders and grants the reader **one** of them with A5-1's grant
//! (`workbench.FolderFollowerGrants`): `system/tree` `get` and `app/files`
//! `get-request` on `files/{id}/*`, and no `system/content`. The reader then asks
//! for the other folder's file by its hash through every road:
//!
//! | road | expected |
//! |---|---|
//! | the shared folder's listing and bytes | served: the positive half, without which the rest proves only that the transport is down |
//! | (a) `system/content` `get` on any namespace, theirs or ours | refused |
//! | (b) `app/files` `get-request` at the unshared path | `403` at dispatch |
//! | (c) at the shared path, naming the other blob | `200`, the hash `missing` |
//! | (d) at the shared path, naming its own blob and the other as a chunk | `200`, the hash `missing` |
//! | the unshared folder's listing | `not-shared` |
//!
//! It is [`crate::domain::files::person_files`]'s
//! `a_peer_reads_a_shared_folders_files_and_their_bytes`, with the owner swapped
//! for another implementation. **No road may return the bytes.**
//!
//! ⚠ **One direction.** This is our reader against their host. The other half,
//! their reader against our host, is not built here.
//!
//! ## The exchange (`XI_FILES_STATE`)
//!
//! We write `reader.pid` (the grant names us, so we exist first), read the host's
//! `host.env`, dial `XI_FILES_WS`, and write `done` so the host exits by itself.
//! `#[ignore]`d: without the host it has nothing to measure, and run without the
//! two variables it fails rather than passing empty.

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::remote_read::{remote_execute, resource_opts};
use crate::domain::files::file_offer;
use crate::domain::files::person_files::{self, handler, read_peer_file_bytes, read_peer_folder};
use entity_hash::Hash;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn host_env(state: &Path) -> HashMap<String, String> {
    let path = state.join("host.env");
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let text = loop {
        if let Ok(t) = std::fs::read_to_string(&path) {
            break t;
        }
        assert!(std::time::Instant::now() < deadline, "no host.env at {} after 120s: the host never seeded", path.display());
        std::thread::sleep(Duration::from_millis(200));
    };
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn hash(env: &HashMap<String, String>, key: &str) -> Hash {
    let hex = &env[key];
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    Hash::from_bytes(&bytes).unwrap_or_else(|e| panic!("{key} is not a wire hash: {e:?}"))
}

fn content_response_lists(result: &entity_entity::Entity, key: &str) -> Vec<Hash> {
    let value: entity_ecf::Value = ciborium::from_reader(result.data.as_slice()).expect("a content-response");
    value
        .as_map()
        .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(key)))
        .and_then(|(_, v)| v.as_array())
        .map(|a| a.iter().map(|v| Hash::from_bytes(v.as_bytes().expect("a bstr")).expect("a hash")).collect())
        .unwrap_or_default()
}

/// Writes `done` however the run ends, so the host exits now rather than at its timeout.
struct Done(PathBuf);
impl Drop for Done {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.0, "");
    }
}

#[tokio::test]
#[ignore = "needs entity-workbench-go's files host listening — `make crossimpl-files`"]
async fn crossimpl_files_read_through_the_folder() {
    let state = PathBuf::from(std::env::var("XI_FILES_STATE").expect("XI_FILES_STATE: the directory shared with the host"));
    let ws = std::env::var("XI_FILES_WS").expect("XI_FILES_WS: the host's ws listener");

    let reader = Peers::new_direct();
    let pid = reader.primary_peer_id().to_string();
    let _done = Done(state.join("done"));
    std::fs::write(state.join("reader.pid"), &pid).expect("reader.pid");
    eprintln!("reader: {pid}");

    let env = host_env(&state);
    let go = env["GO_PID"].clone();
    let (shared_id, private_id) = (env["SHARED_ID"].clone(), env["PRIVATE_ID"].clone());
    let (notes_hash, secret) = (hash(&env, "NOTES_HASH"), hash(&env, "SECRET_HASH"));
    eprintln!("host:   {go}  shared {shared_id}  private {private_id}");

    tokio::time::timeout(Duration::from_secs(20), reader.connect_peer(&pid, ws.clone()))
        .await
        .unwrap_or_else(|_| panic!("connect to {ws} timed out"))
        .unwrap_or_else(|e| panic!("connect to {ws}: {e}"));
    let dispatch = reader.dispatch_handle(&pid).expect("the reader is routed");
    let mut rows: Vec<String> = Vec::new();

    // ── The positive half: the shared folder lists, and its bytes arrive.
    let listing = read_peer_folder(&dispatch, &go, &shared_id).await.unwrap_or_else(|e| panic!("the SHARED folder did not list: {e}"));
    let names: Vec<&str> = listing.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(names, [env["NOTES_REL"].as_str()], "the shared folder did not list as their host wrote it");
    let notes = &listing.files[0];
    assert_eq!(notes.record.content, notes_hash, "the record we decoded names a different blob than the one their host wrote");
    assert!(listing.unreadable.is_empty(), "their record did not decode as ours: {:?}", listing.unreadable);
    let bytes = read_peer_file_bytes(&dispatch, &go, &shared_id, &notes.rel, &notes.record)
        .await
        .unwrap_or_else(|e| panic!("the shared file's BYTES: {e}"));
    assert_eq!(bytes, b"the notes");
    rows.push("shared listing + bytes            served".into());

    // ── (a) By namespace: theirs and ours. The grant carries no `system/content`.
    let mut namespaces = person_files::own_namespaces(&shared_id).to_vec();
    namespaces.extend([env["SHARED_NS"].clone(), env["PRIVATE_NS"].clone()]);
    for ns in &namespaces {
        let leaked = file_offer::pull_in(&dispatch, &go, ns, &secret).await;
        assert!(leaked.is_err(), "their host handed out an UNSHARED folder's bytes through `{ns}`: {leaked:?}");
        rows.push(format!("(a) system/content get `{ns}`  refused: {}", leaked.unwrap_err()));
    }

    // ── (b) The unshared folder's own path: refused at dispatch.
    let private_path = person_files::file_path(&go, &private_id, &env["SECRET_REL"]);
    let leaked = file_offer::pull_file(&dispatch, &go, &private_path, &secret).await;
    assert!(matches!(&leaked, Err(e) if e.contains("status 403")), "the unshared folder's path: {leaked:?}");
    rows.push(format!("(b) get-request, unshared path    {}", leaked.unwrap_err()));

    // ── (c) A shared path, naming the other folder's blob: `missing`, never 404.
    let notes_path = person_files::file_path(&go, &shared_id, &notes.rel);
    let leaked = file_offer::pull_file(&dispatch, &go, &notes_path, &secret).await;
    assert!(
        matches!(&leaked, Err(e) if file_offer::is_not_served(e) && !e.contains("status 404")),
        "another folder's blob through a shared path: {leaked:?}"
    );
    for (label, blob) in [("(c) shared path, other blob      ", secret), ("(d) shared path, other as chunk  ", notes_hash)] {
        let asked = remote_execute(
            &dispatch,
            handler::handler_uri(&go),
            handler::GET_REQUEST.to_string(),
            handler::get_request_params(&blob, &[secret]).unwrap(),
            resource_opts(&notes_path),
        )
        .await
        .unwrap_or_else(|e| panic!("{label}: no answer: {e}"));
        let missing = content_response_lists(&asked.result, "missing");
        assert_eq!(
            (asked.status, asked.included.contains_key(&secret), missing.clone()),
            (200, false, vec![secret]),
            "{label}: a hash outside the record's blob must be answered `missing`, and not served"
        );
        rows.push(format!("{label}status {} · missing {}", asked.status, missing.len()));
    }

    // ── The unshared folder does not list.
    match read_peer_folder(&dispatch, &go, &private_id).await {
        Err(e) => {
            assert_eq!(e.kind(), "not-shared", "an unshared folder must refuse as `not-shared`: {e}");
            rows.push("unshared listing                  not-shared".into());
        }
        Ok(l) => panic!("an unshared folder listed {} row(s) to a stranger", l.files.len()),
    }

    eprintln!("\nFILES-READ-THROUGH-THE-FOLDER — our reader, their host ({go}):");
    for r in &rows {
        eprintln!("  {r}");
    }
}
