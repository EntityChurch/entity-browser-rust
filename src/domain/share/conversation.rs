//! **A conversation's share, authored once** (`B-193` R7).
//!
//! ⭐ **All of it is the SDK's** (`-09-h` step 3): the marker, the share and `taken_back` are
//! `entity_sdk_files::share::conversation` (with this module's full doc), the keep and the default an
//! open applies are `entity_sdk_chat::keep`. Re-exported here at the paths the app has always used;
//! the rows below run them over the app's `Peers`.

pub use entity_sdk_chat::keep::{apply_default, keep};
pub use entity_sdk_files::share::conversation::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use crate::domain::share::{self, Share};

    const NOW: u64 = 1_762_300_000_000;

    /// ⛔⛔ `B-193` R7: a conversation the person stopped sharing stays stopped
    /// when it is opened again — and *share again* brings it back.
    #[tokio::test]
    async fn a_take_back_is_not_undone_by_opening_the_conversation_again() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = Peers::new_direct().primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&me).expect("a local writer");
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
        let writer = peers.dispatch_handle(&me).expect("a local writer");
        assert!(apply_default(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW).await);
        assert!(publish(writer.clone(), me.clone(), "ROOM".into(), other.clone(), NOW + 5).await);
        let shares = share::read_own_shares(&peers, &me);
        assert_eq!(shares.iter().map(|s| s.created_at).collect::<Vec<_>>(), vec![NOW]);
    }
}
