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
    pub notice: Option<FilesNotice>,
}
