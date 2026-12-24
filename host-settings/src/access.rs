//! ⭐ **Give a peer what the native peer's manager holds there** — the Requests row's *Give full
//! access* (operator 12-15: *"one button that gives the full permissions … that may not be the
//! default when we go forward, but it's what we want now"*).
//!
//! ⭐ **A call B answers, and B keeps it current** (12-15 (f)). The caller asks `app/host-settings`
//! `give-full-access` for one peer; B writes that peer's policy entry with **the manager grant built
//! for it** (`entity-browser-backend`'s `manager_grant`) and keeps a marker under
//! [`full_access_prefix`] saying so. B re-seeds the manager grant at every start, and every marked
//! peer's entry with it, so the two cannot drift.
//!
//! ⛔ **It used to be a one-time copy** of the caller's own policy entry, written with
//! `system/capability:configure`. `23823208` then widened the manager grant with a terminal's output
//! subtree; B re-seeded it for the WebView and the browser's copy never changed, so the browser
//! could start a shell, type and hang up, and read none of what it printed (the operator's blank
//! terminal, three reports, `QUESTIONS-2026-12-15-d` T-1).
//!
//! The other peer picks the new entry up at its next refused call (an app renews its grant on a 403
//! and retries), with no reconnect.
//!
//! ⚠ **One policy entry per peer**: a folder shared with that peer later rewrites its entry from its
//! shares (`entity_sdk_files::share::policy`), and full access is gone. B's re-seed sees the entry is
//! no longer the one it wrote (the marker names its hash) and drops the marker instead of
//! overwriting the share. Permissions are to be designed later, in the operator's words; this is the
//! road to test with.

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_dispatch::remote_read::{remote_execute, resource_opts};

/// The operation on [`crate::PATTERN`].
pub const GIVE_FULL_ACCESS: &str = "give-full-access";
/// ⭐ **Take it back**: B removes the entry it wrote for that peer and its marker, and revokes every
/// token the peer holds that the entry gave (`entity-browser-backend`'s `policy`). The peer is left
/// with what B's `default` gives. Same params and resource as [`GIVE_FULL_ACCESS`].
pub const TAKE_FULL_ACCESS: &str = "take-full-access";
/// The request (`{peer}`) and the marker B keeps (`{peer, entry}`).
pub const FULL_ACCESS_TYPE: &str = "app/host-settings/full-access";

/// The key the kernel files `peer`'s policy entry under: its identity hash where the id derives one,
/// else the id (`entity_sdk_files::share::policy_key_for`, the same rule).
pub fn policy_key(peer: &str) -> String {
    entity_crypto::PeerId::from(peer).identity_hex_local().unwrap_or_else(|| peer.to_string())
}

/// `/{host}/system/capability/policy/{key of peer}`.
pub fn policy_path(host: &str, peer: &str) -> String {
    format!("/{host}/system/capability/policy/{}", policy_key(peer))
}

/// `/{host}/app/entity-browser/host/full-access/` — one marker per peer B gave full access.
pub fn full_access_prefix(host: &str) -> String {
    format!("/{host}/app/{}/host/full-access/", entity_sdk_convention::app_paths::CONVENTION_NS)
}

/// The marker for `peer`, and the resource a `give-full-access` for it is checked on.
pub fn full_access_path(host: &str, peer: &str) -> String {
    format!("{}{}", full_access_prefix(host), policy_key(peer))
}

/// ⭐⭐ **B's doorbell for grants**: `/{host}/app/entity-browser/host/grants-changed`, rewritten after
/// every grant B writes or removes, once the tokens it withdrew are revoked (AUDIT-2026-12-17-a).
/// B's `default` entry lets every connected peer read and subscribe to this one record, so a peer
/// learns at once that what it may do on B changed, and renews. It says *when*, never *whose*.
pub fn grants_changed_path(host: &str) -> String {
    format!("/{host}/app/{}/host/grants-changed", entity_sdk_convention::app_paths::CONVENTION_NS)
}

/// The doorbell's entity type: `{changed_at}`, milliseconds, strictly increasing.
pub const GRANTS_CHANGED_TYPE: &str = "app/host-settings/grants-changed";

/// What B keeps for a peer it gave full access: who, and the hash (hex) of the policy entry it
/// wrote, so a re-seed can tell its own entry from one something else wrote since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullAccess {
    pub peer: String,
    pub entry: Option<String>,
}

impl FullAccess {
    pub fn to_entity(&self) -> Result<Entity, String> {
        let mut fields = vec![(text("peer"), text(self.peer.clone()))];
        if let Some(h) = &self.entry {
            fields.push((text("entry"), text(h.clone())));
        }
        Entity::new(FULL_ACCESS_TYPE, to_ecf(&Value::Map(fields))).map_err(|e| format!("full-access entity: {e}"))
    }

    pub fn from_entity(e: &Entity) -> Result<Self, String> {
        if e.entity_type != FULL_ACCESS_TYPE {
            return Err(format!("expected {FULL_ACCESS_TYPE}, got {}", e.entity_type));
        }
        let Value::Map(fields) = ciborium::from_reader(e.data.as_slice()).map_err(|e| format!("cbor: {e}"))? else {
            return Err("not a map".into());
        };
        let get = |k: &str| fields.iter().find(|(key, _)| key.as_text() == Some(k)).and_then(|(_, v)| v.as_text().map(str::to_string));
        let peer = get("peer").filter(|p| !p.is_empty()).ok_or("no `peer`")?;
        Ok(FullAccess { peer, entry: get("entry") })
    }
}

/// **Ask `host` to give `peer` full access.** B decides the scope and keeps it current.
pub async fn give_full_access(d: &DispatchHandle, host: &str, peer: &str) -> Result<(), String> {
    let params = FullAccess { peer: peer.to_string(), entry: None }.to_entity()?;
    let r = remote_execute(
        d,
        crate::handler_uri(host),
        GIVE_FULL_ACCESS.to_string(),
        params,
        resource_opts(&full_access_path(host, peer)),
    )
    .await
    .map_err(|e| e.to_string())?;
    if r.status >= 300 {
        return Err(format!("refused: {}", crate::refusal_text(&r)));
    }
    Ok(())
}

/// **Ask `host` to take full access back from `peer`.** Answered once the peer's tokens are revoked.
pub async fn take_full_access(d: &DispatchHandle, host: &str, peer: &str) -> Result<(), String> {
    let params = FullAccess { peer: peer.to_string(), entry: None }.to_entity()?;
    let r = remote_execute(
        d,
        crate::handler_uri(host),
        TAKE_FULL_ACCESS.to_string(),
        params,
        resource_opts(&full_access_path(host, peer)),
    )
    .await
    .map_err(|e| e.to_string())?;
    if r.status >= 300 {
        return Err(format!("refused: {}", crate::refusal_text(&r)));
    }
    Ok(())
}

/// **`peer` holds full access on `host`, or no longer does**: [`give_full_access`] or
/// [`take_full_access`], the one verb a surface calls with what the person chose.
pub async fn set_full_access(d: &DispatchHandle, host: &str, peer: &str, held: bool) -> Result<(), String> {
    if held {
        give_full_access(d, host, peer).await
    } else {
        take_full_access(d, host, peer).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_round_trips_and_names_a_peer() {
        let m = FullAccess { peer: "them".into(), entry: Some("ab12".into()) };
        assert_eq!(FullAccess::from_entity(&m.to_entity().unwrap()).unwrap(), m);
        let ask = FullAccess { peer: "them".into(), entry: None };
        assert_eq!(FullAccess::from_entity(&ask.to_entity().unwrap()).unwrap(), ask);
        let nobody = Entity::new(FULL_ACCESS_TYPE, to_ecf(&Value::Map(vec![]))).unwrap();
        assert!(FullAccess::from_entity(&nobody).is_err());
    }

    #[test]
    fn the_marker_and_the_entry_are_keyed_alike() {
        let (m, p) = (full_access_path("B", "them"), policy_path("B", "them"));
        assert_eq!(m.rsplit('/').next(), p.rsplit('/').next());
        assert!(m.starts_with(&full_access_prefix("B")));
    }
}
