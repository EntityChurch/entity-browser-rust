//! **A conversation's share, authored once** (`B-193` R7).
//!
//! Talking to somebody grants them read of our side of the room
//! ([`Share::conversation`]), and opening the conversation is the act that says
//! so. Until 11-25 every open re-published the share, so **taking it back in
//! Sharing lasted until the chat was next opened**: a withdrawal the person made
//! was undone, silently, by an act that never said *share again*. That is the
//! shape [`crate::domain::feed::feed_disclosure`] already refuses for the feed,
//! and the same one-shot marker answers it here.
//!
//! ⚠ **The marker is NOT "this conversation is shared".** It is *"the default
//! has been applied to this conversation"*. The state is the share, and the
//! person changes it in Sharing (take back) or in Chat (share again).

use crate::adapters::entity::peers::{rewrite_awaited, Peers, Rewrite};
use crate::adapters::entity::writer_handle::WriterHandle;
use crate::domain::share::{self, Share};

/// `app/state/conversation-shared` — the one-shot marker. Local state about this
/// peer's side of one conversation, never read by a counterpart.
pub const MARKER_TYPE: &str = "app/state/conversation-shared";

/// Every conversation's marker, for a window that renders from them.
pub fn markers_prefix(owner: &str) -> String {
    crate::app_paths::settings_path(crate::app_paths::APP_ID, owner, "conversation-shared/")
}

/// Where one conversation's marker lives: the owner's tree, beside the share.
pub fn marker_path(owner: &str, conversation_id: &str) -> String {
    format!("{}{conversation_id}", markers_prefix(owner))
}

/// The marker entity. Its **presence** is the whole content.
fn marker_entity() -> Result<entity_entity::Entity, String> {
    entity_entity::Entity::new(MARKER_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).map_err(|e| e.to_string())
}

fn share_path(owner: &str, conversation_id: &str, other: &str) -> String {
    crate::app_paths::share_path(crate::app_paths::APP_ID, owner, &Share::conversation(owner, conversation_id, other, 0).id())
}

/// **Apply the default, once** — from the act of opening the conversation.
///
/// ⛔ The marker is the claim, and it is a create; the share follows only the
/// claim that won. A conversation opened before keeps whatever its share set
/// says, so a take-back is never overruled. ⛔ The share is a create too: an
/// open never re-authors a share that is there (a fresh `created_at` on every
/// open re-dirtied the reconcile, and would reset any per-share edit).
///
/// Read awaited, so a cold store is not *nothing there* (`B-161`). `false` =
/// the marker or the share was refused, logged.
pub async fn apply_default(writer: WriterHandle, owner: String, conversation_id: String, other: String, now: u64) -> bool {
    let Ok(marker) = marker_entity() else {
        tracing::warn!("conversation share: the marker would not encode");
        return false;
    };
    let path = marker_path(&owner, &conversation_id);
    match rewrite_awaited(writer.clone(), path, move |now| now.is_none().then(|| marker.clone())).await {
        Rewrite::Wrote | Rewrite::Sent => publish(writer, owner, conversation_id, other, now).await,
        // Applied before: the share set is the person's answer now.
        Rewrite::Left => true,
        Rewrite::NotYet | Rewrite::Refused => false,
    }
}

/// **Share it again** — the person's act, from Chat. A create: a share that is
/// there is left as it is.
pub async fn publish(writer: WriterHandle, owner: String, conversation_id: String, other: String, now: u64) -> bool {
    let share = Share::conversation(&owner, &conversation_id, &other, now);
    let entity = match share::share_entity(&share) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "conversation share: the share would not encode");
            return false;
        }
    };
    let path = share_path(&owner, &conversation_id, &other);
    !matches!(
        rewrite_awaited(writer, path, move |now| now.is_none().then(|| entity.clone())).await,
        Rewrite::NotYet | Rewrite::Refused
    )
}

/// ⭐ **The person took it back**: the default was applied to this conversation
/// and its share is not there. Not *not shared yet* — before the marker lands,
/// this is `false`. A window asking this subscribes [`markers_prefix`] and the
/// shares prefix (D27).
pub fn taken_back(peers: &Peers, owner: &str, conversation_id: &str, other: &str) -> bool {
    peers.has_entity(owner, &marker_path(owner, conversation_id)) && !peers.has_entity(owner, &share_path(owner, conversation_id, other))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_762_300_000_000;

    /// ⛔⛔ `B-193` R7: a conversation the person stopped sharing stays stopped
    /// when it is opened again — and *share again* brings it back.
    #[tokio::test]
    async fn a_take_back_is_not_undone_by_opening_the_conversation_again() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = Peers::new_direct().primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&me).expect("a local writer");
        let shared = || share::read_own_shares(&peers, &me).len();

        assert!(apply_default(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW).await);
        assert_eq!(shared(), 1, "opening a conversation shares our side of it");
        assert!(!taken_back(&peers, &me, "ROOM", &other));

        // The person stops sharing it, in Sharing.
        share::withdraw_share(&writer, &me, &Share::conversation(&me, "ROOM", &other, 0).id());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(taken_back(&peers, &me, "ROOM", &other), "Chat can say so");

        assert!(apply_default(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW + 1).await);
        assert_eq!(shared(), 0, "re-opening the chat re-granted a conversation the person took back");

        assert!(publish(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW + 2).await);
        assert_eq!(shared(), 1);
        assert!(!taken_back(&peers, &me, "ROOM", &other));
    }

    /// An open never re-authors a share that is there: its `created_at` stays.
    #[tokio::test]
    async fn an_open_leaves_a_standing_share_as_it_is() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = Peers::new_direct().primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&me).expect("a local writer");
        assert!(apply_default(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW).await);
        assert!(publish(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW + 5).await);
        let shares = share::read_own_shares(&peers, &me);
        assert_eq!(shares.iter().map(|s| s.created_at).collect::<Vec<_>>(), vec![NOW]);
    }
}
