//! ⭐⭐ **B's one road for changing who may do what on it** (AUDIT-2026-12-17-a).
//!
//! A grant is an entity in B's tree: the policy entry at `system/capability/policy/{key}`. Changing
//! one is three things, and this module does all three, in order, every time:
//!
//! 1. **write the entry** (L0, B stating who may do what on its own tree, as `manager_grant` always
//!    did);
//! 2. **revoke every live token B issued under that key which now exceeds it** — ⛔ a rewritten entry
//!    revokes nothing by itself (`EXTENSION-NETWORK` §6.6 *"a renewal never implies revocation"*;
//!    core §4.2 *a mint revokes nothing*), and B's entries carry no `ttl_ms`, so a token minted under
//!    a wider entry stays spendable for ever unless it is revoked;
//! 3. **ring the doorbell** ([`access::grants_changed_path`]): every connected peer may subscribe to
//!    it through `default`, so a peer whose grant changed renews at once instead of on its next 403.
//!
//! ⭐ **The invariant, stated once and checked statelessly**: *no live token B issued to key K grants
//! more than the kernel's floor plus K's entry (or `default`, when K has none)* — exactly what a
//! handshake would mint now. Checked per key on every write, and for every key at every start
//! ([`enforce_all`]), so a crash between a write and its revokes, an entry removed by hand, or a
//! bridge turned off while B was down is repaired the next time B runs. No ledger is needed: the
//! entry as it stands is the whole question (`entity_capability::is_attenuated`, the strict
//! four-axis relation — not `advertisement_covers`, whose `handlers: ["*"]` carve-out would never
//! count a wildcard token as exceeding anything).
//!
//! A revoke takes the whole token, including what its holder may still do; the holder's
//! `connect:renew` mints what policy gives now (`entity_sdk::capability::carries_withdrawn_authority`'s
//! note). B's own tokens (grantee = B) are never touched: they are B acting as itself.
//!
//! ⛔ **Every policy-entry write in `backend/` goes through [`write`] or [`remove`].**

use std::time::{SystemTime, UNIX_EPOCH};

use entity_capability::{
    default_connection_grants, encode_grant_entry, is_attenuated, read_stored_policy_entry, CapabilityToken, GrantEntry,
    IdScope, PathScope, PolicyEntryReading,
};
use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use entity_hash::Hash;
use entity_sdk::PeerContext;
use entity_types::TYPE_CAP_POLICY_ENTRY;

use entity_browser_host_settings::access;

/// The key every peer without an entry of its own falls back to.
pub const DEFAULT_KEY: &str = "default";

/// `/{b}/system/capability/policy/{key}`.
pub fn entry_path(b: &str, key: &str) -> String {
    format!("/{b}/system/capability/policy/{key}")
}

/// A policy entry for `key` holding `grants`, in the shape the kernel decodes and `configure` writes.
pub fn entry_entity(key: &str, grants: &[GrantEntry]) -> Result<Entity, String> {
    let arr: Vec<Value> = grants
        .iter()
        .map(encode_grant_entry)
        .collect::<Result<_, _>>()
        .map_err(|e| format!("policy entry for {key}: a grant does not encode: {e}"))?;
    let data = to_ecf(&Value::Map(vec![(text("grants"), Value::Array(arr)), (text("peer_pattern"), text(key))]));
    Entity::new(TYPE_CAP_POLICY_ENTRY, data).map_err(|e| format!("policy entry for {key}: {e}"))
}

/// ⭐ **The doorbell's grants, for `default`**: every peer that reaches B may read and subscribe to
/// [`access::grants_changed_path`] and nothing beside it.
pub fn doorbell_grants(b: &str) -> Vec<GrantEntry> {
    let at = vec![access::grants_changed_path(b)];
    let entry = |handler: &str, ops: &[&str]| GrantEntry {
        readable: true,
        handlers: PathScope::new(vec![handler.to_string()]),
        resources: PathScope::new(at.clone()),
        operations: IdScope::new(ops.iter().map(|o| o.to_string()).collect()),
        peers: None,
        constraints: None,
        allowances: None,
    };
    vec![entry("system/tree", &["get"]), entry("system/subscription", &["subscribe", "unsubscribe"])]
}

/// **Write `key`'s entry, revoke what it withdrew, ring.** The entry's hash.
///
/// ⭐ **An entry B writes never gives less than `default`** (what any peer reaching B gets: the
/// doorbell, the rendezvous while served). An entry suppresses `default` (core §4.4), so without this
/// GIVING a peer something was a narrowing: its connect-time token (floor + `default`) exceeded the
/// new entry and was revoked, and the subscription it followed the doorbell under ended with it —
/// measured, 12-17: the ring never reached the peer it was for. So write `default` first.
pub async fn write(ctx: &PeerContext, b: &str, key: &str, grants: &[GrantEntry]) -> Result<Hash, String> {
    let mut all = grants.to_vec();
    if key != DEFAULT_KEY {
        for g in entry_grants(ctx, b, DEFAULT_KEY, now_ms()).unwrap_or_default() {
            if !all.contains(&g) {
                all.push(g);
            }
        }
    }
    let (hash, _) = ctx
        .store()
        .put_async(&entry_path(b, key), entry_entity(key, &all)?)
        .await
        .map_err(|e| format!("policy entry for {key} not written: {e}"))?;
    settle(ctx, b, Some(key)).await;
    Ok(hash)
}

/// **Remove `key`'s entry, revoke what it withdrew, ring.** `true` when there was one.
pub async fn remove(ctx: &PeerContext, b: &str, key: &str) -> Result<bool, String> {
    let (removed, _) = ctx
        .store()
        .remove_async(&entry_path(b, key))
        .await
        .map_err(|e| format!("policy entry for {key} not removed: {e}"))?;
    settle(ctx, b, Some(key)).await;
    Ok(removed)
}

/// **At start**: every key's live tokens against its entry as it stands, then ring once.
pub async fn enforce_all(ctx: &PeerContext, b: &str) -> usize {
    settle(ctx, b, None).await
}

/// Revoke, then ring. A failed revoke is logged loudly and retried at the next write or start: the
/// invariant is re-checked from the tree every time, so nothing is lost by failing here.
async fn settle(ctx: &PeerContext, b: &str, only: Option<&str>) -> usize {
    let revoked = match revoke_beyond_policy(ctx, b, only).await {
        Ok(n) => n,
        Err(e) => {
            log::error!("⛔ grants on {}: a withdrawn token could not be revoked: {e}", short(b));
            0
        }
    };
    if revoked > 0 {
        log::info!("grants on {}: revoked {revoked} token(s) that exceeded their entry", short(b));
    }
    if let Err(e) = ring(ctx, b).await {
        log::warn!("grants on {}: the doorbell did not ring: {e}", short(b));
    }
    revoked
}

/// What a handshake under `key` would grant now: the floor, plus `key`'s entry — or `default`'s when
/// `key` has none. An entry that does not decode, or has ended, grants nothing and still suppresses
/// `default` (core -F F12, F15).
fn grantable_now(ctx: &PeerContext, b: &str, key: &str, now_ms: u64) -> Vec<GrantEntry> {
    let mut out = default_connection_grants();
    out.extend(entry_grants(ctx, b, key, now_ms).or_else(|| entry_grants(ctx, b, DEFAULT_KEY, now_ms)).unwrap_or_default());
    out
}

/// What `key`'s entry grants now: `None` when nothing is bound there; empty when what is bound does
/// not decode or has ended (it still matches, and suppresses `default`).
fn entry_grants(ctx: &PeerContext, b: &str, key: &str, now_ms: u64) -> Option<Vec<GrantEntry>> {
    let entity = ctx.store().get(&entry_path(b, key))?;
    Some(match read_stored_policy_entry(&entity) {
        PolicyEntryReading::Entry(e) if e.expires_at.is_none_or(|at| at > now_ms) => e.grants,
        _ => Vec::new(),
    })
}

/// ⭐ **The invariant** (module doc): revoke every live root B issued under `only` (every key, when
/// `None`) that is not an attenuation of what that key may be granted now. The count revoked.
async fn revoke_beyond_policy(ctx: &PeerContext, b: &str, only: Option<&str>) -> Result<usize, String> {
    let now = now_ms();
    let me = ctx.identity_hash().to_hex();
    let mut owner_cap = None;
    let mut revoked = 0;
    for (at, entity) in ctx.store().list_entities(&entity_sdk::capability::issued_prefix(b)) {
        let Ok(token) = CapabilityToken::from_entity(&entity) else {
            log::warn!("grants on {}: an issuance record that is not a token, left as it is: {at}", short(b));
            continue;
        };
        let key = token.grantee.to_hex();
        if key == me || only.is_some_and(|k| k != key) || !entity_sdk::capability::is_live_root(&token, now) {
            continue;
        }
        if ctx.store().has(&entity_hash::revocation_marker_path(b, &entity.content_hash)) {
            continue;
        }
        let ceiling = CapabilityToken { grants: grantable_now(ctx, b, &key, now), expires_at: None, ..token.clone() };
        if is_attenuated(&token, &ceiling, b) {
            continue;
        }
        let cap = match &owner_cap {
            Some(c) => c,
            None => owner_cap.insert(
                ctx.store()
                    .get(&entity_sdk::capability::owner_capability_path(b))
                    .ok_or("the owner capability is not bound; nothing can be revoked")?,
            ),
        };
        let params = entity_sdk::capability::revoke_params(&entity.content_hash, Some("grant withdrawn"))
            .map_err(|e| e.to_string())?;
        let opts = entity_handler::ExecuteOptions { capability: Some(cap.clone()), ..Default::default() };
        let r = ctx
            .execute("system/capability", "revoke", params, opts)
            .await
            .map_err(|e| format!("revoke {}: {e}", entity.content_hash))?;
        if r.status >= 300 {
            return Err(format!("revoke {}: status {}", entity.content_hash, r.status));
        }
        log::info!("grants on {}: revoked a token of {} that exceeded its entry", short(b), short(&key));
        revoked += 1;
    }
    Ok(revoked)
}

/// Rewrite the doorbell with a later `changed_at` than it held.
async fn ring(ctx: &PeerContext, b: &str) -> Result<(), String> {
    let path = access::grants_changed_path(b);
    let before = ctx.store().get(&path).and_then(|e| changed_at(&e)).unwrap_or(0);
    let at = now_ms().max(before + 1);
    let entity = Entity::new(access::GRANTS_CHANGED_TYPE, to_ecf(&Value::Map(vec![(text("changed_at"), Value::Integer(at.into()))])))
        .map_err(|e| e.to_string())?;
    ctx.store().put_async(&path, entity).await.map(|_| ()).map_err(|e| e.to_string())
}

/// The doorbell's `changed_at`.
fn changed_at(e: &Entity) -> Option<u64> {
    let Value::Map(fields) = ciborium::from_reader::<Value, _>(e.data.as_slice()).ok()? else { return None };
    fields.iter().find(|(k, _)| k.as_text() == Some("changed_at")).and_then(|(_, v)| v.as_integer()).and_then(|i| u64::try_from(i).ok())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn short(pid: &str) -> &str {
    &pid[..12.min(pid.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(handler: &str, resource: &str, op: &str) -> GrantEntry {
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![handler.into()]),
            resources: PathScope::new(vec![resource.into()]),
            operations: IdScope::new(vec![op.into()]),
            peers: None,
            constraints: None,
            allowances: None,
        }
    }

    fn token(grants: Vec<GrantEntry>) -> CapabilityToken {
        CapabilityToken {
            minted_under: None,
            grants,
            granter: entity_capability::Granter::Single(Hash::zero()),
            grantee: Hash::zero(),
            parent: None,
            created_at: 0,
            expires_at: None,
            not_before: None,
            delegation_caveats: None,
            nonce: None,
        }
    }

    /// ⛔ **Why the invariant is `is_attenuated` and never `advertisement_covers`**: the second counts a
    /// `handlers: ["*"]` grant as covered by ANY non-empty entry (its universal-handler carve-out), so a
    /// wildcard token would never be found to exceed a narrowed entry — the widest token, the one that
    /// most needs revoking.
    #[test]
    fn a_wildcard_token_exceeds_a_narrow_entry() {
        let narrow = vec![grant("system/tree", "/B/app/x/*", "get")];
        let wild = token(vec![grant("*", "/B/*", "*")]);
        assert!(!is_attenuated(&wild, &token(narrow.clone()), "B"), "a wildcard token read as within a narrow entry");
        assert!(
            entity_capability::advertisement_covers(&narrow, &wild.grants[0], "B"),
            "the carve-out this module avoids is gone; the note above can go with it"
        );
        let within = token(vec![grant("system/tree", "/B/app/x/y/*", "get")]);
        assert!(is_attenuated(&within, &token(narrow), "B"), "an attenuated token read as exceeding its entry");
    }

    /// The doorbell is one path, read and subscribed, and nothing beside it.
    #[test]
    fn the_doorbell_grants_name_one_record() {
        let gs = doorbell_grants("B");
        assert_eq!(gs.len(), 2);
        for g in &gs {
            assert_eq!(g.resources.include, vec![access::grants_changed_path("B")]);
            assert!(!g.operations.include.iter().any(|o| o == "put" || o == "*"), "{g:?}");
        }
    }
}
