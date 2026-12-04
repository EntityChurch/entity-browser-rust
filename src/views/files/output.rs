//! What the Files renderer draws — plain data, no DOM.

use crate::file_kinds::{FileRow, Place};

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
    /// Derived from `rows` by [`crate::file_tree::folder_of`], so it cannot
    /// disagree with them. For a place with no stored nesting this is the root
    /// with every file directly in it, which renders exactly as the flat list
    /// did.
    pub folder: crate::file_tree::Folder,
    /// Where in the place that folder is — `""` for its root. The breadcrumb's
    /// input, and **session-only** (see `FilesWindow::cwd`).
    pub cwd: String,
    /// ⭐ `(folder id, what to show)` for each of the person's folders
    /// (`APP-CONVENTION-FILES` F-1, `B-106`).
    ///
    /// The tree keys on the **id**, so a crumb built from `cwd`'s segments has
    /// an opaque id in it and nothing to show for it — this is what it reads.
    /// Empty for every place but *My files*.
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
    /// ⭐ *Shared with me*, when that is what the window is showing — drawn
    /// **instead of** the place. `None` otherwise.
    pub shared: Option<super::shared::SharedOutput>,
    /// ⭐⭐ The open folder **follows another peer's** (`B-122`): whose, what the
    /// last sync found, and what is waiting for the person. `None` for a folder
    /// that is only ours.
    pub kept: Option<KeptView>,
}

/// A kept folder, as its panel draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptView {
    pub folder_id: String,
    /// What to call the peer it follows.
    pub from_name: String,
    /// The last recorded sync; `None` before the first one lands.
    pub status: Option<crate::folder_sync::Status>,
    pub syncing: bool,
    /// Files changed on both peers, waiting for the person.
    pub conflicts: Vec<crate::folder_sync::Conflict>,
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
