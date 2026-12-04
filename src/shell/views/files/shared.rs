//! ⭐ **Shared with me** — folders other peers have shared with this one, read
//! live from them (`APP-CONVENTION-FILES` F-7's consumer half).
//!
//! Not a [`crate::domain::files::file_kinds::Place`]: a place is a filter over rows in **this**
//! tree, read synchronously, and these folders are in somebody else's — every
//! answer here is a round trip that can be refused or never land. So the state
//! is its own, **session-only** (it is a cache of another party's answers, not
//! a fact about the profile), and every load carries its three outcomes apart.
//!
//! ⚠ **Opening is view only**: a file's bytes are read from the owner, now.
//! *Keep on this peer* is the one act that copies — F-11's pull plus the byte
//! pass, in [`crate::domain::files::folder_sync`] — and *kept* is said only off its answer.

use std::collections::BTreeMap;

use crate::domain::files::person_files::{PeerFolderListing, SharedFolder};
use crate::adapters::entity::remote_read::RemoteReadError;

/// Show *Shared with me* and ask every known peer again (`value` ignored).
pub const SHARED_EVENT: &str = "files_shared";
/// Open one shared folder (`value` = `"{owner}|{folder_id}"`), or go back to
/// the list (`value` = `""`).
pub const SHARED_OPEN_EVENT: &str = "files_shared_open";
/// Save one file of the open shared folder to this device (`value` = its path
/// inside the folder).
pub const SHARED_SAVE_EVENT: &str = "files_shared_save";
/// ⭐ Keep the open shared folder on this peer (`value` = `"{owner}|{folder_id}"`).
pub const KEEP_EVENT: &str = "files_keep";
/// Sync one kept folder now (`value` = our folder id).
pub const SYNC_NOW_EVENT: &str = "files_sync_now";
/// Sync one kept folder now **past the other peer's open conflict**, once
/// (`value` = our folder id) — the person's escape from the hold (`B-136` §5).
pub const TAKE_ANYWAY_EVENT: &str = "files_take_anyway";
/// Stop syncing one kept folder (`value` = our folder id). The folder stays.
pub const STOP_KEEP_EVENT: &str = "files_stop_keep";
/// Settle one conflict (`value` = `"{ours|theirs|both}|{folder_id}|{path}"`).
pub const RESOLVE_EVENT: &str = "files_resolve";
/// Compare both versions of one conflict (`value` = `"{folder_id}|{path}"`), or
/// close the comparison (`value` = `""`) — `B-136`.
pub const COMPARE_EVENT: &str = "files_compare";
/// Turn the open folder's *keep both* rule on or off (`value` =
/// `"on|{folder_id}"` / `"off|{folder_id}"`) — the person's act (F-13).
pub const KEEP_BOTH_RULE_EVENT: &str = "files_keep_both_rule";
/// Keep one file of a keep-both pair (`value` = `"original|{folder_id}|{copy}"`
/// or `"copy|{folder_id}|{copy}"`).
pub const KEEP_COPY_EVENT: &str = "files_keep_copy";
/// Compare a keep-both pair (`value` = `"{folder_id}|{copy}"`), or close it (`""`).
pub const COMPARE_COPY_EVENT: &str = "files_compare_copy";

/// One remote answer, with its outcomes kept apart: a refusal is not an empty
/// answer, and neither is a peer that never answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load<T> {
    Loading,
    Ready(T),
    /// `kind` is [`RemoteReadError::kind`] — `not-shared` · `faulted` ·
    /// `unreachable` — so the renderer picks a sentence by outcome.
    Failed { kind: &'static str, why: String },
}

impl<T> From<Result<T, RemoteReadError>> for Load<T> {
    fn from(r: Result<T, RemoteReadError>) -> Self {
        match r {
            Ok(v) => Load::Ready(v),
            Err(e) => Load::Failed { kind: e.kind(), why: e.to_string() },
        }
    }
}

/// The view's session state. Shared with the spawned loads, which write their
/// answers back into it.
#[derive(Debug, Default)]
pub struct SharedState {
    /// Is *Shared with me* what the window is showing?
    pub showing: bool,
    /// Every peer asked, and what each said.
    pub owners: BTreeMap<String, Load<Vec<SharedFolder>>>,
    /// The folder opened from the list, and its listing.
    pub open: Option<(SharedFolder, Load<PeerFolderListing>)>,
}

impl SharedState {
    /// Every folder any peer has answered with, in the order the list draws.
    pub fn folders(&self) -> impl Iterator<Item = &SharedFolder> {
        self.owners.values().filter_map(|l| match l {
            Load::Ready(fs) => Some(fs.iter()),
            _ => None,
        })
        .flatten()
    }

    /// Find a folder the list is showing, by the value its button carries.
    pub fn find(&self, value: &str) -> Option<SharedFolder> {
        let (owner, id) = value.split_once('|')?;
        self.folders().find(|f| f.owner == owner && f.folder_id == id).cloned()
    }

    /// Record an open folder's listing — **only if that folder is still the one
    /// open**. A slow answer for a folder the person has since left must not
    /// draw under the name of the one they are looking at.
    pub fn land_listing(&mut self, owner: &str, folder_id: &str, listing: Load<PeerFolderListing>) {
        if let Some((f, slot)) = self.open.as_mut() {
            if f.owner == owner && f.folder_id == folder_id {
                *slot = listing;
            }
        }
    }
}

/// What the renderer draws for *Shared with me* — plain data, names resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedOutput {
    /// `(peer id, what to call them, what they said)`, in peer-id order.
    pub owners: Vec<(String, String, Load<Vec<SharedFolder>>)>,
    /// `(the folder, what to call its owner, its listing)`.
    pub open: Option<(SharedFolder, String, Load<PeerFolderListing>)>,
    /// ⭐ The open folder is already kept here, as this folder of ours.
    pub open_kept_as: Option<String>,
}

impl SharedOutput {
    pub fn from_state(state: &SharedState, name: impl Fn(&str) -> String) -> Self {
        SharedOutput {
            owners: state.owners.iter().map(|(pid, load)| (pid.clone(), name(pid), load.clone())).collect(),
            open: state.open.as_ref().map(|(f, l)| (f.clone(), name(&f.owner), l.clone())),
            open_kept_as: None,
        }
    }

    /// Is any peer still answering? The list says so rather than looking final.
    pub fn loading(&self) -> bool {
        self.owners.iter().any(|(_, _, l)| matches!(l, Load::Loading))
    }
}

/// Every peer worth asking: everyone this profile has connected to — the same
/// population the share picker offers, so *who can I share with* and *who
/// might have shared with me* are one list (`AP77`: derive the population).
pub fn owners_to_ask(peers: &crate::adapters::entity::peers::Peers, me: &str) -> Vec<String> {
    let mut out: Vec<String> = crate::adapters::connectivity::connections::read_connections(peers)
        .into_iter()
        .map(|c| c.remote_pid)
        .filter(|pid| pid != me)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(owner: &str, id: &str, label: &str) -> SharedFolder {
        SharedFolder { owner: owner.into(), folder_id: id.into(), label: label.into(), versions: false, copy_of: None, unsettled: false }
    }

    #[test]
    fn a_refusal_is_not_an_empty_answer() {
        let refused: Load<Vec<SharedFolder>> =
            Err::<Vec<SharedFolder>, _>(RemoteReadError::NotShared { path: "/a/".into() }).into();
        assert!(matches!(refused, Load::Failed { kind: "not-shared", .. }));
        let gone: Load<Vec<SharedFolder>> =
            Err::<Vec<SharedFolder>, _>(RemoteReadError::Unreachable { detail: "x".into() }).into();
        assert!(matches!(gone, Load::Failed { kind: "unreachable", .. }));
        let empty: Load<Vec<SharedFolder>> = Ok(Vec::new()).into();
        assert_eq!(empty, Load::Ready(Vec::new()));
    }

    #[test]
    fn a_button_value_finds_only_a_folder_the_list_is_showing() {
        let mut s = SharedState::default();
        s.owners.insert("alice".into(), Load::Ready(vec![folder("alice", "f1", "Holiday")]));
        s.owners.insert("bob".into(), Load::Failed { kind: "not-shared", why: String::new() });
        assert_eq!(s.find("alice|f1").map(|f| f.label), Some("Holiday".into()));
        assert_eq!(s.find("bob|f1"), None, "a folder id under the wrong owner is not that folder");
        assert_eq!(s.find("alice"), None);
    }

    /// ⛔ The race the guard exists for: open A, open B, A's slow listing lands.
    #[test]
    fn a_late_listing_for_a_folder_already_left_is_dropped() {
        let mut s = SharedState { open: Some((folder("alice", "f2", "Work"), Load::Loading)), ..SharedState::default() };
        s.land_listing("alice", "f1", Load::Ready(PeerFolderListing::default()));
        assert_eq!(s.open.as_ref().map(|(_, l)| l.clone()), Some(Load::Loading));
        s.land_listing("alice", "f2", Load::Ready(PeerFolderListing::default()));
        assert!(matches!(s.open.as_ref().map(|(_, l)| l), Some(Load::Ready(_))));
    }
}
