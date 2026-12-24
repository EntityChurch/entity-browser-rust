//! ⭐ **Shared with me** — folders other peers have shared with this one, read
//! live from them (`APP-CONVENTION-FILES` F-7's consumer half).
//!
//! Not a [`crate::domain::files::file_kinds::Place`]: a place is a filter over rows in **this**
//! tree, read synchronously, and these folders are in somebody else's — every
//! answer here is a round trip that can be refused or never land. So the state
//! is its own, **session-only** (it is a cache of another party's answers, not
//! a fact about the profile), and every load carries its three outcomes apart.
//!
//! ⚠ **Opening is view only**: a file's bytes are read from the owner, now, one
//! level and one page at a time (`B-226`). Two acts keep anything, one per role:
//! *Add to my files* (*Can edit*) — F-11's pull plus the byte pass, in
//! [`crate::domain::files::folder_sync`], and *kept* is said only off its answer;
//! *Save a copy to my files* (*Can view*) — a new folder of ours, frozen.

use std::collections::BTreeMap;

use crate::domain::files::person_files::{PeerLevel, SharedFolder};
use crate::adapters::entity::remote_read::RemoteReadError;

/// Show *Shared with me* and ask every known peer again (`value` ignored).
pub const SHARED_EVENT: &str = "files_shared";
/// Open one shared folder (`value` = `"{owner}|{folder_id}"`), or go back to
/// the list (`value` = `""`).
pub const SHARED_OPEN_EVENT: &str = "files_shared_open";
/// Go to one level of the open shared folder (`value` = the path inside it,
/// `""` = its top) — one level per open, never the whole tree (`B-226`).
pub const SHARED_DIR_EVENT: &str = "files_shared_dir";
/// Show another page of the open level (`value` = the page, from 0).
pub const SHARED_PAGE_EVENT: &str = "files_shared_page";
/// Save one file of the open shared folder to this device (`value` = its path
/// inside the folder).
pub const SHARED_SAVE_EVENT: &str = "files_shared_save";
/// ⭐ *Add to my files* — join the open shared folder on this peer, for a
/// *Can edit* share (`value` = `"{owner}|{folder_id}"`).
pub const KEEP_EVENT: &str = "files_keep";
/// ⭐ *Save a copy to my files* — a new folder of ours holding what the open
/// shared folder holds now, frozen (`value` = `"{owner}|{folder_id}"`). A
/// *Can view* share's one way to keep anything.
pub const SAVE_COPY_EVENT: &str = "files_save_copy";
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
/// From a file's row to its open conflict (`value` = `"{folder_id}|{path}"`) — `B-372`: the folder's
/// top, where the conflict and its choices are, with the comparison open.
pub const ROW_CONFLICT_EVENT: &str = "files_row_conflict";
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
    /// The folder opened from the list, and where in it the person is.
    pub open: Option<OpenShared>,
    /// ⭐ A folder to open when its owner answers (`"{owner}|{folder_id}"`) — the window was aimed at it (a
    /// notice's *Open*) before the list it lives in had loaded.
    pub want: Option<String>,
}

/// One open shared folder: the level showing and the page of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenShared {
    pub folder: SharedFolder,
    /// The path inside the folder (`""` = its top).
    pub dir: String,
    pub page: usize,
    pub level: Load<PeerLevel>,
}

impl OpenShared {
    pub fn at(folder: SharedFolder, dir: &str, page: usize) -> Self {
        OpenShared { folder, dir: dir.to_string(), page, level: Load::Loading }
    }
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

    /// What to do with [`Self::want`] now: `Some(value)` to open it (its owner answered with it), and the want is
    /// spent once its owner has answered at all, or is not being asked, or the list is no longer showing.
    pub fn take_want(&mut self) -> Option<String> {
        let value = self.want.clone()?;
        let owner = value.split_once('|').map_or("", |(o, _)| o);
        if self.showing && matches!(self.owners.get(owner), Some(Load::Loading)) {
            return None;
        }
        self.want = None;
        (self.showing && self.find(&value).is_some()).then_some(value)
    }

    /// Record a level's answer — **only if that folder, level and page are still
    /// the ones open**. A slow answer for a place the person has since left must
    /// not draw under the name of the one they are looking at.
    pub fn land_level(&mut self, owner: &str, folder_id: &str, dir: &str, page: usize, level: Load<PeerLevel>) {
        if let Some(open) = self.open.as_mut() {
            if open.folder.owner == owner && open.folder.folder_id == folder_id && open.dir == dir && open.page == page {
                open.level = level;
            }
        }
    }
}

/// What the renderer draws for *Shared with me* — plain data, names resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedOutput {
    /// `(peer id, what to call them, what they said)`, in peer-id order.
    pub owners: Vec<(String, String, Load<Vec<SharedFolder>>)>,
    /// The open folder, and what to call its owner.
    pub open: Option<(OpenShared, String)>,
    /// ⭐ The open folder is already kept here, as this folder of ours.
    pub open_kept_as: Option<String>,
}

impl SharedOutput {
    pub fn from_state(state: &SharedState, name: impl Fn(&str) -> String) -> Self {
        SharedOutput {
            owners: state.owners.iter().map(|(pid, load)| (pid.clone(), name(pid), load.clone())).collect(),
            open: state.open.as_ref().map(|o| (o.clone(), name(&o.folder.owner))),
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
    people(peers, me)
}

/// **The peers a folder is shared with or asked about: people, not this
/// machine's own infrastructure.** Everyone this profile has connected to,
/// minus `me` and minus a system peer — on a desktop, the window's own backend,
/// which the share picker offered as a person to share with (`B-130` item 2).
/// One population for the picker and for *Shared with me* (`AP77`); the rule
/// for *system* is `PeerDescriptor::describe`'s, not a second one.
pub fn people(peers: &crate::adapters::entity::peers::Peers, me: &str) -> Vec<String> {
    use crate::adapters::desktop::peer_display::{PeerDescriptor, PeerRole};
    let mut out: Vec<String> = crate::adapters::connectivity::connections::read_connections(peers)
        .into_iter()
        .map(|c| c.remote_pid)
        .filter(|pid| pid != me)
        .filter(|pid| PeerDescriptor::describe(peers, pid, &Default::default()).role != PeerRole::System)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(owner: &str, id: &str, label: &str) -> SharedFolder {
        SharedFolder { owner: owner.into(), folder_id: id.into(), label: label.into(), versions: false, unsettled: false }
    }

    /// `B-130` item 2: the desktop's own backend is connected to like anyone
    /// else, and the share picker offered it as a person.
    #[test]
    fn this_machines_backend_is_not_a_person_to_share_with() {
        use crate::adapters::desktop::peer_display::SYSTEM_BACKEND_LABEL;
        let mut peers = crate::adapters::entity::peers::PeerHost::new(crate::adapters::entity::peers::Peers::new_direct());
        let backend = "2KNativeSystemBackend1".to_string();
        peers.register_backend_peer_primary(
            backend.clone(),
            Some(SYSTEM_BACKEND_LABEL.to_string()),
            vec!["ws://127.0.0.1:4041".to_string()],
        );
        let writer = crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers);
        writer.add(&backend);
        writer.add("2KSomeoneElse1");
        let me = peers.primary_peer_id().to_string();
        assert_eq!(people(&peers, &me), vec!["2KSomeoneElse1".to_string()]);
        assert_eq!(owners_to_ask(&peers, &me), vec!["2KSomeoneElse1".to_string()]);
    }

    #[test]
    fn a_refusal_is_not_an_empty_answer() {
        let refused: Load<Vec<SharedFolder>> =
            Err::<Vec<SharedFolder>, _>(RemoteReadError::NotShared { path: "/a/".into() }).into();
        assert!(matches!(refused, Load::Failed { kind: "not-shared", .. }));
        let gone: Load<Vec<SharedFolder>> =
            Err::<Vec<SharedFolder>, _>(RemoteReadError::Unreachable { detail: crate::adapters::entity::dispatch_handle::DispatchError::worker("x".into()) }).into();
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

    /// ⛔ The race the guard exists for: open A, open B, A's slow listing lands —
    /// and the same one level down: open `trip`, go back up, `trip` lands.
    #[test]
    fn a_late_level_for_a_place_already_left_is_dropped() {
        let mut s = SharedState { open: Some(OpenShared::at(folder("alice", "f2", "Work"), "", 0)), ..SharedState::default() };
        let level = |s: &SharedState| s.open.as_ref().map(|o| o.level.clone());
        s.land_level("alice", "f1", "", 0, Load::Ready(PeerLevel::default()));
        assert_eq!(level(&s), Some(Load::Loading), "another folder's answer");
        s.land_level("alice", "f2", "trip", 0, Load::Ready(PeerLevel::default()));
        assert_eq!(level(&s), Some(Load::Loading), "a level the person has left");
        s.land_level("alice", "f2", "", 1, Load::Ready(PeerLevel::default()));
        assert_eq!(level(&s), Some(Load::Loading), "a page the person has left");
        s.land_level("alice", "f2", "", 0, Load::Ready(PeerLevel::default()));
        assert!(matches!(level(&s), Some(Load::Ready(_))));
    }

    /// ⭐ An aimed open waits for its owner, opens the folder if the owner has it, and is spent either way — never
    /// a second open later, and never one after the person has left *Shared with me*.
    #[test]
    fn a_wanted_folder_opens_when_its_owner_answers_and_the_want_is_spent_once() {
        let mut s = SharedState { showing: true, want: Some("alice|f1".into()), ..SharedState::default() };
        s.owners.insert("alice".into(), Load::Loading);
        assert_eq!(s.take_want(), None, "still loading: wait");
        assert!(s.want.is_some());
        s.owners.insert("alice".into(), Load::Ready(vec![folder("alice", "f1", "Holiday")]));
        assert_eq!(s.take_want().as_deref(), Some("alice|f1"));
        assert_eq!(s.take_want(), None, "spent");

        // The owner answered without it, or refused: spent, nothing opened.
        s.want = Some("alice|gone".into());
        assert_eq!(s.take_want(), None);
        assert!(s.want.is_none());
        s.owners.insert("bob".into(), Load::Failed { kind: "unreachable", why: String::new() });
        s.want = Some("bob|f1".into());
        assert_eq!(s.take_want(), None);
        assert!(s.want.is_none());
        // An owner not being asked at all, or the person left the list: spent.
        s.want = Some("carol|f1".into());
        assert_eq!(s.take_want(), None);
        assert!(s.want.is_none());
        s.owners.insert("alice".into(), Load::Loading);
        s.want = Some("alice|f1".into());
        s.showing = false;
        assert_eq!(s.take_want(), None);
        assert!(s.want.is_none());
    }
}
