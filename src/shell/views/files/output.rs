//! What the Files renderer draws — plain data, no DOM.

use crate::domain::files::file_kinds::{FileRef, FileRow, Place};

/// The last thing a press did, beside the list it acted on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesNotice {
    Info(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct FilesOutput {
    pub peer_id: String,
    pub place: Place,
    /// Every place with how many files it holds, in [`Place::ALL`] order.
    pub counts: Vec<(Place, usize)>,
    /// **Every** file in the selected place, flat — what *Download all* packs
    /// and what the empty-state asks about.
    ///
    /// ⚠ **Not what the list draws.** A person sees [`Self::folder`], which is
    /// one folder's worth; this is the whole place. The two answer different
    /// questions and `AP83` is the reason they are both here: *a surface that
    /// COUNTS and one that SHOWS must agree*, so the count on the place chip
    /// and the archive an export writes both come from this field, while
    /// navigation comes from the other.
    pub rows: Vec<FileRow>,
    /// ⭐ **The folder the person is looking at** (`B-83`) — its sub-folders and
    /// the files directly in it, already sorted.
    ///
    /// Derived from `rows` by [`crate::domain::files::file_tree::folder_of`], so it cannot
    /// disagree with them. For a place with no stored nesting this is the root
    /// with every file directly in it, which renders exactly as the flat list
    /// did.
    ///
    /// ⚠ **Test-only since `f720ae73` (`B-131`):** the window draws [`Self::browse`], which is built from
    /// this; the tests keep checking the derivation here.
    #[cfg(test)]
    pub folder: crate::domain::files::file_tree::Folder,
    /// Where in the place that folder is — `""` for its root. The breadcrumb's
    /// input, and **session-only** (see `FilesWindow::cwd`).
    pub cwd: String,
    /// ⭐ `(folder id, what to show)` for each of the person's folders
    /// (`APP-CONVENTION-FILES` F-1, `B-106`).
    ///
    /// The tree keys on the **id**, so a crumb built from `cwd`'s segments has
    /// an opaque id in it and nothing to show for it — this is what it reads.
    /// Empty for every place but *My files*. Test-only, as [`Self::folder`].
    #[cfg(test)]
    pub folder_labels: Vec<(String, String)>,
    /// ⭐⭐ **Who can see the folder a person is looking at** (`B-9`'s rule in
    /// product form: *privacy is a grant*). `None` when the open place is not a
    /// folder of the person's.
    pub folder_sharing: Option<FolderSharing>,
    /// ⛔ **F-8** — entities inside the open folder that are not records of this
    /// convention, as `(path, why)`. *One row that does not decode costs that
    /// row, never the listing*, and the person is told which: a person cannot
    /// tell an empty folder from a folder whose listing failed.
    pub unreadable: Vec<(String, String)>,
    pub notice: Option<FilesNotice>,
    /// ⭐ `B-131` — the rows, the crumbs and the controls, as drawn.
    pub browse: Browse,
    /// ⭐ *Shared with me*, when that is what the window is showing — drawn
    /// **instead of** the place. `None` otherwise.
    pub shared: Option<super::shared::SharedOutput>,
    /// ⭐⭐ The open folder **follows another peer's** (`B-122`): whose, what the
    /// last sync found, and what is waiting for the person. `None` for a folder
    /// that is only ours.
    pub kept: Option<KeptView>,
    /// ⭐ `B-136` §2 — the open folder's *keep both* rule and the pairs it made.
    /// `None` when the folder is not synced with anyone (the rule decides
    /// nothing for a folder only this peer writes).
    pub keep_both: Option<KeepBothView>,
}

/// A synced folder's keep-both rule (F-13) and the copies it has made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepBothView {
    pub folder_id: String,
    /// Does THIS peer's folder record say keep-both? (The other device's record
    /// catches up with the next sync; until then pulls carry the disagreement
    /// rule, so nothing is resolved by either.)
    pub on: bool,
    /// `(original, copy)`, as `folder_sync::keep_both_pairs` finds them.
    pub pairs: Vec<(String, String)>,
    /// The one pair being compared, keyed by the COPY's path.
    pub compare: Option<CompareView>,
}

/// A kept folder, as its panel draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptView {
    pub folder_id: String,
    /// What to call the peers it follows, every member joined.
    pub from_name: String,
    /// ⭐ Each member's last recorded sync, one per member this peer pulls from
    /// (`B-216` item 2): the folder is current with one and away from another,
    /// and only a line per member can say which.
    pub members: Vec<MemberSync>,
    pub syncing: bool,
    /// Files changed on both peers, waiting for the person.
    pub conflicts: Vec<crate::domain::files::folder_sync::Conflict>,
    /// The one conflict being compared, if the person asked (`B-136`).
    pub compare: Option<CompareView>,
}

/// One member of a kept folder, as its line draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberSync {
    pub peer_id: String,
    pub name: String,
    /// The last recorded sync with this member; `None` before the first lands.
    pub status: Option<crate::domain::files::folder_sync::Status>,
}

impl MemberSync {
    /// The one word a line, and a gate, says about this member.
    pub fn state(&self) -> &'static str {
        match &self.status {
            None => "none",
            // Held before the folder ever landed is still waiting, not missing,
            // when every file it lists is here.
            Some(s) if s.waiting && s.missing.is_empty() => "waiting",
            Some(s) if !s.kept => "missing",
            // Reached, and nothing to pull: not a network fault (`B-214`).
            Some(s) if !s.current && s.unversioned => "unversioned",
            Some(s) if !s.current => "away",
            Some(_) => "current",
        }
    }
}

impl KeptView {
    /// The folder's one word, from its members'. ⛔ **`missing` and `waiting`
    /// win**: bytes not on this peer, or a member holding us, is the folder's
    /// fact whoever reported it. Then **`current` if any member is**: what is
    /// here is level with someone. Then `unversioned`, a member that answered
    /// with nothing to pull; `away` only when no member answered.
    pub fn state(&self) -> &'static str {
        let states: Vec<&str> = self.members.iter().map(MemberSync::state).collect();
        ["missing", "waiting", "current", "unversioned", "away"].into_iter().find(|s| states.contains(s)).unwrap_or("none")
    }
}

/// A conflict being compared, and what reading both versions found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareView {
    pub path: String,
    pub load: CompareLoad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareLoad {
    Loading,
    Ready(crate::domain::files::folder_sync::Comparison),
    Failed(String),
}

/// ⭐⭐ **Who can see one of the person's folders** (`APP-CONVENTION-FILES` F-7,
/// `B-9`).
///
/// ⛔ **Every field here is read from the SHARE SET**, which is the only record
/// of the fact — there is no second list of who-can-see-what anywhere
/// (`AP82`), and the Sharing window is a second *surface* over the same record
/// rather than a second answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSharing {
    /// The folder's id — what a grant's `resources` is scoped to (F-1).
    pub folder_id: String,
    /// What a person calls it.
    pub label: String,
    /// `(peer id, what to call them)` for everyone the folder is shared with,
    /// in authored order.
    pub shared_with: Vec<(String, String)>,
    /// `(peer id, what to call them)` for every peer this profile knows and has
    /// **not** shared it with — the picker's options.
    ///
    /// ⚠ Derived by difference from the share's own audience rather than
    /// filtered at the renderer, so the *share* control and the *stop sharing*
    /// list cannot both offer the same peer.
    pub candidates: Vec<(String, String)>,
    /// Which candidate the picker is pointing at.
    pub selected: String,
    /// ⭐ May the people it is shared with **keep it in sync** — F-12's versions
    /// grant, on the one share record, so it is one answer for the whole list.
    pub syncable: bool,
}

/// ⭐ **What a row IS, for the acts the person's files permit** (`B-131`):
/// rename, move, delete. Encodable into a DOM event value.
///
/// ⛔ Folders are addressed by **id** and directories/files by their path inside
/// a folder — never by a label (F-1), so a rename cannot move what a pending
/// press points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// One of the person's folders (`files/{id}/`) — a unit of sharing.
    Folder { id: String },
    /// A directory inside one of them.
    Dir { folder: String, rel: String },
    /// A file — in one of the person's folders, or in one of the other places.
    File(FileRef),
}

impl Entry {
    pub fn encode(&self) -> String {
        match self {
            Entry::Folder { id } => format!("pfolder|{id}"),
            Entry::Dir { folder, rel } => format!("pdir|{folder}|{rel}"),
            Entry::File(f) => format!("file|{}", f.encode()),
        }
    }

    pub fn decode(value: &str) -> Option<Entry> {
        let (tag, rest) = value.split_once('|')?;
        match tag {
            "pfolder" if !rest.is_empty() && !rest.contains('|') => Some(Entry::Folder { id: rest.to_string() }),
            "pdir" => {
                let (folder, rel) = rest.split_once('|')?;
                (!folder.is_empty() && !rel.is_empty())
                    .then(|| Entry::Dir { folder: folder.to_string(), rel: rel.to_string() })
            }
            "file" => FileRef::decode(rest).map(Entry::File),
            _ => None,
        }
    }

    /// `(folder id, path inside it)` for a thing inside one of the person's
    /// folders — what rename, move and delete act on.
    pub fn in_folder(&self) -> Option<(&str, &str)> {
        match self {
            Entry::Dir { folder, rel } => Some((folder, rel)),
            Entry::File(FileRef::InFolder { folder, rel }) => Some((folder, rel)),
            _ => None,
        }
    }

    /// May the person rename it? Their folders, directories and files — not an
    /// app's save, offer or working file, which belong to their app.
    pub fn renamable(&self) -> bool {
        matches!(self, Entry::Folder { .. }) || self.in_folder().is_some()
    }

    /// May it move? A folder is a top-level unit (F-1) and stays where it is.
    pub fn movable(&self) -> bool {
        self.in_folder().is_some()
    }

    pub fn removable(&self) -> bool {
        match self {
            Entry::Folder { .. } | Entry::Dir { .. } => true,
            Entry::File(f) => f.actions().contains(&crate::domain::files::file_kinds::FileAction::Remove),
        }
    }
}

/// One row of the list, as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What the person may act on — `None` for a folder in an app's place,
    /// which is a path in that app's storage and nothing the person owns.
    pub entry: Option<Entry>,
    pub name: String,
    pub group: crate::base::file_types::Group,
    /// Bytes — a folder's total, a file's own.
    pub size: u64,
    /// Files at or below a folder; `None` for a file.
    pub count: Option<usize>,
    pub when_ms: Option<u64>,
    /// The second line under the name: where a search found it, whose app it is.
    pub detail: Option<String>,
    /// Where pressing the name goes: a folder's path in this place.
    pub open_path: Option<String>,
    /// The source row, for a file — its own actions (save, offer, …) read it.
    pub row: Option<FileRow>,
}

/// The inline form at the foot of the list — never `prompt()` / `confirm()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    NewFolder,
    Rename { entry: Entry, name: String },
    Delete { entry: Entry, name: String },
    /// ⭐ *Open with…* (HOST-FILES §8): which app should open this file.
    OpenWith { entry: Entry, name: String },
    /// ⭐ `B-148`: *this is N files, X — upload them?* Asked before a big batch
    /// starts; the files wait in the window until the answer.
    ConfirmUpload { files: usize, bytes: u64 },
}

/// The *Open with…* list for the file the form names — computed each render,
/// because the apps' declarations arrive as their releases are fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWith {
    /// The file's ending, as matched (`None`: the name has none).
    pub ext: Option<String>,
    pub choices: Vec<OpenChoice>,
    /// Apps whose release is still being fetched, so whose `x-opens` is unknown.
    pub pending: usize,
}

/// One app that can open the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenChoice {
    /// The launcher's selection key — the value the choice sends back.
    pub selection: String,
    pub name: String,
    /// `edit` (write grant) or `view` (read grant).
    pub edit: bool,
    /// Where to open it: the app's release, for the Apps window to launch.
    /// `None` when the app is already running here — the running app is handed
    /// the file and nothing new opens (§8).
    pub launch: Option<crate::base::entity_ref::EntityRef>,
}

/// The view's controls, beside [`FilesOutput`]'s data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Browse {
    /// The rows to draw, in order: the open folder's, or a search's.
    pub items: Vec<Item>,
    /// `(path, what to show)` from the root of the place to where we are.
    pub crumbs: Vec<(String, String)>,
    /// Is this the person's own files — where folders are made and files moved?
    pub editable: bool,
    pub search: String,
    pub find: Option<crate::base::file_types::Find>,
    pub form: Option<Form>,
    /// The choices for an open [`Form::OpenWith`].
    pub open_with: Option<OpenWith>,
    /// Something picked up to move: what, and its name.
    pub moving: Option<(Entry, String)>,
    /// Can what is being moved be put down here?
    pub can_drop_here: bool,
    /// ⭐ `B-148`: the upload running now, for its progress line and *Stop*.
    pub upload: Option<super::upload::Progress>,
}

#[cfg(test)]
mod kept_state_tests {
    use super::{KeptView, MemberSync};
    use crate::domain::files::folder_sync::Status;

    fn member(peer: &str, status: Option<Status>) -> MemberSync {
        MemberSync { peer_id: peer.into(), name: peer.into(), status }
    }
    fn kept(members: Vec<MemberSync>) -> KeptView {
        KeptView { folder_id: "f".into(), from_name: String::new(), members, syncing: false, conflicts: vec![], compare: None }
    }
    const CURRENT: Status =
        Status { kept: true, current: true, landed: true, files: 1, held: 1, missing: vec![], why: None, waiting: false, unversioned: false };

    /// ⭐ `B-216` item 2: one member away and one current is a folder level with
    /// someone, and the away member keeps its own word on its own line.
    #[test]
    fn a_folder_current_with_one_member_and_away_from_another_reads_current_and_says_which() {
        let away = Status { current: false, why: Some("unreachable".into()), ..CURRENT };
        let v = kept(vec![member("x", Some(CURRENT)), member("y", Some(away))]);
        assert_eq!(v.state(), "current");
        assert_eq!(v.members.iter().map(MemberSync::state).collect::<Vec<_>>(), ["current", "away"]);
    }

    #[test]
    fn bytes_not_here_or_a_member_holding_us_is_the_folders_word_whoever_reported_it() {
        let missing = Status { kept: false, held: 0, missing: vec!["a.md".into()], ..CURRENT };
        assert_eq!(kept(vec![member("x", Some(CURRENT)), member("y", Some(missing))]).state(), "missing");
        let waiting = Status { waiting: true, ..CURRENT };
        assert_eq!(kept(vec![member("x", Some(CURRENT)), member("y", Some(waiting))]).state(), "waiting");
    }

    /// ⭐ `B-214`: a member reached with versions off is not *away*, and a folder
    /// current with another member is still current.
    #[test]
    fn a_member_with_versions_off_is_unversioned_never_away() {
        let off = Status { current: false, unversioned: true, ..CURRENT };
        assert_eq!(member("x", Some(off.clone())).state(), "unversioned");
        assert_eq!(kept(vec![member("x", Some(off.clone()))]).state(), "unversioned");
        let away = Status { current: false, ..CURRENT };
        assert_eq!(kept(vec![member("x", Some(off.clone())), member("y", Some(away))]).state(), "unversioned");
        assert_eq!(kept(vec![member("x", Some(off)), member("y", Some(CURRENT))]).state(), "current");
    }

    #[test]
    fn away_only_when_no_member_answered_and_none_before_any_sync() {
        let away = Status { current: false, ..CURRENT };
        assert_eq!(kept(vec![member("x", Some(away.clone())), member("y", None)]).state(), "away");
        assert_eq!(kept(vec![member("x", None)]).state(), "none");
    }
}
