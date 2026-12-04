//! Reading, publishing and withdrawing this peer's own shares — the writes a person makes.

use super::*;

/// Every share this peer publishes, sorted by title (so the list does not
/// reshuffle under the cursor when one is added — tree order is by content
/// hash, which is effectively random).
///
/// **Worker-arm note:** a caller must subscribe [`crate::app_paths::shares_prefix`]
/// for this to be populated, because a tree read there is a cache mirror seeded
/// only for subscribed prefixes. The monolith cannot catch a missing
/// subscription (every window is open and two subscribe the whole tree), so a
/// surface reading this owes a lone-window test.
pub fn read_own_shares(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Vec<Share> {
    read_own_shares_settled_or_not(peers, peer_id).0
}

/// The share set from the mirror: a share held and not read yet is left out
/// (`B-161`), so this is for render, never for authoring — [`reconcile_pass`]
/// reads by dispatch.
pub(super) fn read_own_shares_settled_or_not(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> (Vec<Share>, bool) {
    let prefix = crate::app_paths::shares_prefix(crate::app_paths::APP_ID, peer_id);
    let mut settled = true;
    let mut out: Vec<Share> = peers
        .tree_listing(peer_id, &prefix)
        .into_iter()
        .filter_map(|entry| {
            let id = entry.path.strip_prefix(&prefix)?;
            if id.is_empty() || id.contains('/') {
                return None; // one level; defensive — it never nests today
            }
            let entity = match peers.read_for_write(peer_id, &entry.path) {
                crate::adapters::entity::peers::WriteBase::Here(e) => e,
                crate::adapters::entity::peers::WriteBase::Absent => return None, // unbound since the listing
                crate::adapters::entity::peers::WriteBase::NotYet => {
                    settled = false;
                    return None;
                }
            };
            // The publisher is the namespace we just read, which is what makes
            // it a fact rather than a claim (§4).
            match decode_share(&entity, peer_id) {
                Ok(share) => Some(share),
                // Reported rather than swallowed, and the three outcomes stay
                // apart. A share that will not decode is a share whose policy
                // this pass is about to omit — silence here is a grant quietly
                // not authored.
                Err(ShareDecodeError::NotAShare { entity_type }) => {
                    tracing::debug!(
                        path = %entry.path,
                        entity_type = %entity_type,
                        "shares: skipping a non-share entity under the shares prefix"
                    );
                    None
                }
                Err(e) => {
                    tracing::warn!(path = %entry.path, error = %e, "shares: undecodable");
                    None
                }
            }
        })
        .collect();
    out.sort_by(|a, b| a.title.cmp(&b.title).then(a.id().cmp(&b.id())));
    (out, settled)
}

/// Publish a share: write its manifest. **That is all it does** — the grant is
/// authored by [`ShareSync`]'s reconcile, which the manifest write dirties. A
/// surface says *shared* on [`change_status`], read from the tree, not on this
/// (`B-176` item 4).
///
/// The split is deliberate and it is what makes this callable from a spawned
/// ingest task. Authoring needs `&Peers` and the *complete* share set; a write
/// needs neither. Trying to do both here was the version that had to be
/// reverted (it read a possibly-unseeded Worker mirror and authored a union
/// computed from nothing). Publishing is a write; authoring is a reconcile.
pub fn publish_share(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    share: &Share,
) -> Result<(), String> {
    writer.put(
        crate::app_paths::share_path(crate::app_paths::APP_ID, peer_id, &share.id()),
        share_entity(share)?,
    );
    Ok(())
}

/// Withdraw a share: drop its manifest. As with [`publish_share`], the policy
/// half is the reconcile's — the removal dirties the same prefix, and the next
/// pass ([`reconcile_pass`]) narrows the entry AND revokes every token already
/// issued that carries what was withdrawn (`B-164`). Narrowing alone would not
/// be a withdrawal: a connected grantee's token lives [`SHARE_TOKEN_TTL_MS`].
///
/// ⛔ **This returns when the row is written, which is not when the withdrawal
/// is done**: the revoke lands with the next pass. A surface says what
/// [`WithdrawalNotice::claim`] permits over [`change_status`] (`B-176` item 4),
/// never on this call's return.
///
/// Withdrawal removes the *name* and, once the reconcile lands, the *grant*. It
/// does not unpublish the bytes: content is hash-addressed and `handle_get`
/// serves by hash without consulting the §6.4.2 presence binding, so a peer
/// holding the content id can still fetch it (buildout item 21). The surface
/// must keep saying "stop sharing", never "delete".
pub fn withdraw_share(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    share_id: &str,
) {
    writer.remove(crate::app_paths::share_path(
        crate::app_paths::APP_ID,
        peer_id,
        share_id,
    ));
}
