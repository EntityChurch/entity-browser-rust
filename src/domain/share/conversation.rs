//! **A conversation's share, authored once** (`B-193` R7).
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_sdk_files::share::conversation`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `WriterHandle`, a
//! window watch, or the app's words.

pub use entity_sdk_files::share::conversation::*;

use crate::adapters::entity::peers::{rewrite_awaited, Rewrite};
use entity_sdk_port::port::HostPeer;
use crate::adapters::entity::writer_handle::WriterHandle;
use crate::domain::share::{self, Share};

/// The marker entity. Its **presence** is the whole content.
fn marker_entity() -> Result<entity_entity::Entity, String> {
    entity_entity::Entity::new(MARKER_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).map_err(|e| e.to_string())
}

/// The keep record. Its **presence** is the whole content (`B-333`).
fn keep_entity() -> Result<entity_entity::Entity, String> {
    entity_entity::Entity::new(
        entity_sdk_convention::chat::CONVERSATION_KEEP_TYPE,
        entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![])),
    )
    .map_err(|e| e.to_string())
}

/// Where this peer's keep of `other`'s side of `conversation_id` lives.
pub fn keep_path(owner: &str, conversation_id: &str, other: &str) -> String {
    crate::app_paths::conversation_keep_path(crate::app_paths::APP_ID, owner, conversation_id, other)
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
/// ⭐ **The default is two declarations, not one** (`B-333`, DX §20-6): the share
/// (*they may read our side*) and the keep (*we keep their side current*). Each
/// is withdrawn on its own; taking the share back leaves the keep.
///
/// Read awaited, so a cold store is not *nothing there* (`B-161`). `false` =
/// the marker, the share or the keep was refused, logged.
pub async fn apply_default(writer: WriterHandle, owner: String, conversation_id: String, other: String, now: u64) -> bool {
    let Ok(marker) = marker_entity() else {
        tracing::warn!("conversation share: the marker would not encode");
        return false;
    };
    let path = marker_path(&owner, &conversation_id);
    match rewrite_awaited(writer.clone(), path, move |now| now.is_none().then(|| marker.clone())).await {
        Rewrite::Wrote | Rewrite::Sent => {
            let shared = publish(writer.clone(), owner.clone(), conversation_id.clone(), other.clone(), now).await;
            let kept = keep(writer, owner, conversation_id, other).await;
            shared && kept
        }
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

/// ⭐ **Keep `other`'s side of this conversation current** (`B-333`). A create:
/// a keep that is there is left as it is. `false` = refused, logged.
pub async fn keep(writer: WriterHandle, owner: String, conversation_id: String, other: String) -> bool {
    let entity = match keep_entity() {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "conversation keep: the record would not encode");
            return false;
        }
    };
    let path = keep_path(&owner, &conversation_id, &other);
    !matches!(
        rewrite_awaited(writer, path, move |now| now.is_none().then(|| entity.clone())).await,
        Rewrite::NotYet | Rewrite::Refused
    )
}

/// ⭐ **Stop keeping it** — withdraw the keep (`B-333`), and nothing else: the
/// share, *whether they may read us*, is untouched. Removes what it read, awaited.
/// `true` when no keep remains.
#[cfg_attr(not(test), allow(dead_code))] // Chat's *stop keeping* control lands when the duty keeps conversations (design -07-g §7 step 5); until then keeping one changes nothing visible
pub async fn stop_keeping(writer: WriterHandle, owner: String, conversation_id: String, other: String) -> bool {
    let path = keep_path(&owner, &conversation_id, &other);
    match writer.load_at(&path).await {
        Ok(None) => true,
        Ok(Some(held)) => match writer.remove_over(path, held.content_hash).await {
            Ok(crate::adapters::entity::writer_handle::Over::Bound) => true,
            // Rewritten between the read and the removal: nothing was removed.
            Ok(crate::adapters::entity::writer_handle::Over::Moved) => {
                tracing::warn!("conversation keep: the keep moved while it was withdrawn; nothing was removed");
                false
            }
            Err(e) => {
                tracing::warn!(error = %e, "conversation keep: the withdrawal was refused");
                false
            }
        },
        Err(e) => {
            tracing::warn!(error = %e, "conversation keep: could not read the keep to withdraw it");
            false
        }
    }
}

/// ⭐ **The person took it back**: the default was applied to this conversation
/// and its share is not there. Not *not shared yet* — before the marker lands,
/// this is `false`. A window asking this subscribes [`markers_prefix`] and the
/// shares prefix (D27).
pub fn taken_back(port: &dyn HostPeer, conversation_id: &str, other: &str) -> bool {
    let owner = &port.peer_id();
    port.hash_at(&marker_path(owner, conversation_id)).is_some() && port.hash_at(&share_path(owner, conversation_id, other)).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;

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
        assert!(!taken_back(&peers.folder_peer(&me), "ROOM", &other));

        // The person stops sharing it, in Sharing.
        share::withdraw_share(&writer, &me, &Share::conversation(&me, "ROOM", &other, 0).id());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(taken_back(&peers.folder_peer(&me), "ROOM", &other), "Chat can say so");

        assert!(apply_default(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW + 1).await);
        assert_eq!(shared(), 0, "re-opening the chat re-granted a conversation the person took back");

        assert!(publish(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW + 2).await);
        assert_eq!(shared(), 1);
        assert!(!taken_back(&peers.folder_peer(&me), "ROOM", &other));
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
