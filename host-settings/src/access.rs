//! ⭐ **Give a peer what the caller holds on a native peer** — the Requests row's *Give full access*
//! (operator 12-15: *"one button that gives the full permissions … that may not be the default when
//! we go forward, but it's what we want now"*).
//!
//! The caller is a peer that administers B: it holds the manager grant B seeds for its window
//! (`entity-browser-backend`'s `manager_grant`): the terminal, repositories, files, B's settings,
//! authoring grants. Its own policy entry is read from B and written again under the other peer's
//! key with `system/capability:configure`, so the entry is exactly as wide as what the caller
//! presents and S-15 rule 1 admits it. Nothing here restates the scope: it stays B's to say. The
//! other peer picks it up at its next refused call (an app renews its grant on a 403 and retries),
//! with no reconnect.
//!
//! ⚠ **One policy entry per peer**: a folder shared with that peer later rewrites its entry from its
//! shares (`entity_sdk_files::share::policy`), and full access is gone. Permissions are to be
//! designed later, in the operator's words; this is the road to test with.

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_dispatch::remote_read::{read_entity_at, remote_execute, resource_opts};

/// The policy entry's type (`system/capability:configure` takes it as params).
const POLICY_ENTRY: &str = entity_types::TYPE_CAP_POLICY_ENTRY;

/// The key the kernel reads `peer`'s policy entry under: its identity hash where the id derives one,
/// else the id (`entity_sdk_files::share::policy_key_for`, the same rule).
fn policy_key(peer: &str) -> String {
    entity_crypto::PeerId::from(peer).identity_hex_local().unwrap_or_else(|| peer.to_string())
}

/// `/{host}/system/capability/policy/{key of peer}`.
fn policy_path(host: &str, peer: &str) -> String {
    format!("/{host}/system/capability/policy/{}", policy_key(peer))
}

/// **Give `peer` on `host` exactly what `me` (the dispatch's own peer) holds there.**
pub async fn give_full_access(d: &DispatchHandle, host: &str, me: &str, peer: &str) -> Result<(), String> {
    let mine = read_entity_at(d, host, &policy_path(host, me))
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "this peer holds no grant there to give".to_string())?;
    let params = params_for(&mine, &policy_key(peer))?;
    let r = remote_execute(
        d,
        format!("entity://{host}/system/capability"),
        "configure".to_string(),
        params,
        resource_opts(&policy_path(host, peer)),
    )
    .await
    .map_err(|e| e.to_string())?;
    if r.status >= 300 {
        return Err(format!("refused: status {}", r.status));
    }
    Ok(())
}

/// The `configure` params that file `entry`'s grants, unchanged, under `key`.
fn params_for(entry: &Entity, key: &str) -> Result<Entity, String> {
    let body: Value = ciborium::from_reader(entry.data.as_slice()).map_err(|e| format!("the grant does not decode: {e}"))?;
    let Value::Map(fields) = body else {
        return Err("the grant is not a map".into());
    };
    let grants = fields
        .into_iter()
        .find(|(k, _)| matches!(k, Value::Text(t) if t == "grants"))
        .map(|(_, v)| v)
        .filter(|v| matches!(v, Value::Array(a) if !a.is_empty()))
        .ok_or_else(|| "the grant names nothing".to_string())?;
    Entity::new(POLICY_ENTRY, to_ecf(&Value::Map(vec![(text("grants"), grants), (text("peer_pattern"), text(key))])))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_capability::{encode_grant_entry, GrantEntry, IdScope, PathScope};

    fn field(e: &Entity, k: &str) -> Option<Value> {
        let Value::Map(f) = ciborium::from_reader::<Value, _>(e.data.as_slice()).unwrap() else { panic!("not a map") };
        f.into_iter().find(|(key, _)| *key == text(k)).map(|(_, v)| v)
    }

    /// The grants go across unchanged, and only the key is the new peer's.
    #[test]
    fn full_access_files_the_same_grants_under_the_peers_key() {
        let grant = GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["host/process".into()]),
            resources: PathScope::new(vec!["/B/host/process/*".into()]),
            operations: IdScope::new(vec!["spawn".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        };
        let arr = Value::Array(vec![encode_grant_entry(&grant).unwrap()]);
        let mine = Entity::new(POLICY_ENTRY, to_ecf(&Value::Map(vec![(text("grants"), arr), (text("peer_pattern"), text("me"))]))).unwrap();
        let theirs = params_for(&mine, "them").unwrap();
        // Canonical encoding orders a grant's keys: compare as stored, both sides.
        assert_eq!(field(&theirs, "grants"), field(&mine, "grants"));
        assert!(matches!(field(&theirs, "grants"), Some(Value::Array(a)) if a.len() == 1));
        assert_eq!(field(&theirs, "peer_pattern"), Some(text("them")));
        assert_eq!(theirs.entity_type, POLICY_ENTRY);
    }

    #[test]
    fn an_entry_granting_nothing_gives_nothing() {
        let empty = Entity::new(POLICY_ENTRY, to_ecf(&Value::Map(vec![(text("grants"), Value::Array(vec![]))]))).unwrap();
        assert!(params_for(&empty, "them").is_err());
    }
}
