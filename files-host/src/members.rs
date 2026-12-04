//! ⭐⭐ **A folder's members, as this peer pulls them** — `DESIGN-2026-11-27-s` §3, on
//! `PROPOSAL-APP-CONVENTION-FILES` A6-1, A7-1 and A7-2.
//!
//! **A folder is `files/{id}/`, the same id at every member, and no member is its
//! origin.** This peer keeps it current by pulling it from each peer it has a record
//! for here: `/{me}/app/entity-browser/folder-members/{id}/{remote}`, one record per
//! pair. The local prefix is `files/{id}/` and so is the remote one (A7-1), so a record
//! carries no prefix, and nothing a remote supplies can choose one (A7-2).
//!
//! ⛔ **Written only by an act of the person at THIS peer**, or by a call this peer
//! grants for it: sharing a folder to sync with a peer, joining one, stopping.
//! **Never derived** from a share record, an offer, another member's audience, or a
//! matching id or label (A7-2's last sentence). Nothing records membership on the
//! wire, and these records are host-local, off the folder (F-14, A10-1).

use entity_entity::Entity;

use crate::person_files;

/// `app/entity-browser/folder-member` — this peer pulls the folder named by the
/// path from the peer named by the path. The data is empty: the path is the record.
pub(crate) const MEMBER_TYPE: &str = "app/entity-browser/folder-member";

/// Every member record this peer holds is under here.
pub fn members_prefix(me: &str) -> String {
    entity_browser_convention::app_paths::folder_members_prefix(entity_browser_convention::app_paths::APP_ID, me)
}

/// This peer pulls `files/{folder_id}/` from `remote`.
pub fn member_path(me: &str, folder_id: &str, remote: &str) -> String {
    entity_browser_convention::app_paths::folder_member_path(entity_browser_convention::app_paths::APP_ID, me, folder_id, remote)
}

/// The record. Empty data, so every record is one entity (dedup), and its presence
/// is the whole fact.
pub fn member_entity() -> Entity {
    Entity::new(MEMBER_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(Vec::new()))).expect("an empty map encodes")
}

/// Every `(folder id, remote peer)` this peer pulls, sorted. A path that is not a
/// valid folder id over a peer id, or an entity of another type, is skipped: it
/// cannot be pulled, and it must not hide the others.
pub fn list_members(port: &dyn crate::port::FolderPeer, me: &str) -> Vec<(String, String)> {
    let prefix = members_prefix(me);
    let mut out: Vec<(String, String)> = port
        .list(&prefix)
        .into_iter()
        .filter_map(|entry| {
            let (folder, remote) = entry.path.strip_prefix(&prefix)?.split_once('/')?;
            if !person_files::valid_folder_id(folder) || remote.is_empty() || remote.contains('/') || remote == me {
                return None;
            }
            (port.read(&entry.path).entity()?.entity_type == MEMBER_TYPE).then(|| (folder.to_string(), remote.to_string()))
        })
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_record_names_its_folder_and_remote_by_its_path_alone() {
        let p = member_path("me", "f0", "them");
        assert!(p.starts_with(&members_prefix("me")));
        assert_eq!(p.strip_prefix(&members_prefix("me")), Some("f0/them"));
        assert_eq!(member_entity(), member_entity(), "one record, whatever wrote it");
    }
}
