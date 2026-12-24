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
    /// Does THIS peer's copy of the folder's rule say keep-both
    /// (`person_files::rule_keeps_both`)? ⚠ A change decides a merge only once
    /// a merge base holds it, which the card says beside the toggle.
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
    /// Was it made here? Then the person's act is *Stop sharing* — with
    /// everyone, viewers too — not *Leave*, which is for a folder somebody
    /// shared with them (11-29).
    pub made_here: bool,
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
        // ⛔ `Status::state`, the word `since` is carried on — one function.
        self.status.as_ref().map_or("none", |s| s.state())
    }

    /// ⭐ **What this member's row says about syncing** (`B-232` item 5): the
    /// row already names them, so the line does not. `when` formats a wall-clock
    /// ms in the person's locale — the platform's on the page, a fake under test.
    ///
    /// Only *current* and *away* carry a time: they are the two states a person
    /// asks *since when* about, and [`Status::since`] answers both truthfully.
    /// ⛔ *Files not here yet* is the FOLDER's fact, whoever reported it, so a
    /// row never says it: [`KeptView::folder_line`] does, once.
    pub fn sentence(&self, when: &dyn Fn(u64) -> String) -> String {
        let t = crate::i18n::t;
        let Some(s) = &self.status else { return t("files.sync_row_none", &[]) };
        match (self.state(), s.since) {
            ("waiting", _) => t("files.sync_row_waiting", &[]),
            // Never *in sync*: the records came over and some bytes did not.
            // Which ones is the folder's line.
            // ⛔ *Missing* with nothing missing is a folder that has not landed
            // from them yet, every file here: not *files to come*.
            ("missing", _) if s.missing.is_empty() => t("files.sync_row_none", &[]),
            ("missing", _) => t("files.sync_row_missing", &[]),
            ("unversioned", _) => t("files.sync_row_unversioned", &[]),
            // ⛔ Reached and answered is never *couldn't reach* (W1). These
            // carry no time: what a person asks of them is *why*, and the
            // reason is on the line's hover.
            ("refused", _) => t("files.sync_row_refused", &[]),
            ("gone", _) => t("files.sync_row_gone", &[]),
            ("failed", _) => t("files.sync_row_failed", &[]),
            ("away", Some(at)) => t("files.sync_row_away_since", &[("when", &when(at))]),
            ("away", None) => t("files.sync_row_away", &[]),
            (_, Some(at)) => t("files.sync_row_current_since", &[("when", &when(at))]),
            (_, None) => t("files.sync_row_current", &[]),
        }
    }
}

impl KeptView {
    /// The folder's one word, from its members'. ⛔ **`missing` and `waiting`
    /// win**: bytes not on this peer, or a member holding us, is the folder's
    /// fact whoever reported it. Then **`current` if any member is**: what is
    /// here is level with someone. Then the members that ANSWERED without
    /// bringing us level — `unversioned`, `refused`, `gone`, `failed` — and
    /// `away` only when no member answered.
    pub fn state(&self) -> &'static str {
        let states: Vec<&str> = self.members.iter().map(MemberSync::state).collect();
        ["missing", "waiting", "current", "unversioned", "refused", "gone", "failed", "away"].into_iter().find(|s| states.contains(s)).unwrap_or("none")
    }

    /// ⭐ **The folder's own line, said once above its people** (`B-232` item 5):
    /// which files are not on this peer yet, or that every one is. ⛔ *Every
    /// file is on this peer* only off a status that ran the byte pass, which is
    /// what the old per-member sentences claimed it for (current, away,
    /// waiting); before any sync, or against a member with versions off, it
    /// says nothing.
    pub fn folder_line(&self) -> Option<String> {
        let t = crate::i18n::t;
        match self.state() {
            "missing" => {
                // Only a status that names a file not here says so: one that
                // has not landed yet with every file here names none, and
                // *Not here yet:* followed by nothing is what it drew (11-30).
                let s = self.members.iter().filter_map(|m| m.status.as_ref()).find(|s| s.state() == "missing" && !s.missing.is_empty())?;
                Some(t(
                    "files.kept_status_missing",
                    &[
                        ("held", &s.held.to_string()),
                        ("files", &s.files.to_string()),
                        ("names", &s.missing.join(", ")), // i18n-ignore — a separator between file paths
                    ],
                ))
            }
            "current" | "away" | "waiting" | "refused" | "gone" | "failed" => Some(t("files.sync_all_here", &[])),
            _ => None,
        }
    }
}

/// ⭐⭐ **One row per person** (`B-232` item 5): who they are to this folder,
/// how syncing with them stands, and the one act — joined from the SHARE SET
/// (who can see it, `FolderSharing`) and the MEMBER RECORDS (who it syncs with,
/// `KeptView`). Each is still the only record of its fact (`AP82`); this is one
/// surface over both, so a person is never listed twice in two vocabularies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub peer: String,
    pub name: String,
    pub relation: Relation,
    /// ⭐ Has the person named them (`B-232` item 7)? An unnamed person reads
    /// as a short id, and their row asks to be named.
    pub named: bool,
    /// Their sync line's source: a member this peer pulls from. `None` for a
    /// *Can view* person (they do not sync) and for a folder nobody syncs.
    pub sync: Option<MemberSync>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// They shared this folder with us. Their act is *Leave*.
    SharedBy,
    /// We shared it with them, with this role. Their act is *Stop sharing*.
    SharedWith { can_edit: bool },
    /// A member we sync with whom neither record above names — said rather than
    /// dropped, because a sync with nobody on the list would be unexplained.
    Member,
}

/// A name is a name when it is not the short id `display_name` falls back to.
fn is_named(peer: &str, name: &str) -> bool {
    name != crate::base::ids::short_pid(peer)
}

/// The rows, in the order a person reads them: who shared it with us, then
/// everyone it is shared with in authored order, then any other member.
pub fn people(sharing: &FolderSharing, kept: Option<&KeptView>) -> Vec<Person> {
    let mut members: Vec<MemberSync> = kept.map(|k| k.members.clone()).unwrap_or_default();
    let mut take = |peer: &str| members.iter().position(|m| m.peer_id == peer).map(|i| members.remove(i));
    let mut out = Vec::new();
    if let Some((peer, name)) = &sharing.shared_by {
        out.push(Person { peer: peer.clone(), name: name.clone(), named: is_named(peer, name), relation: Relation::SharedBy, sync: take(peer) });
    }
    for p in &sharing.shared_with {
        out.push(Person {
            peer: p.peer.clone(),
            name: p.name.clone(),
            named: is_named(&p.peer, &p.name),
            relation: Relation::SharedWith { can_edit: p.can_edit },
            sync: take(&p.peer),
        });
    }
    out.extend(members.into_iter().map(|m| Person {
        peer: m.peer_id.clone(),
        name: m.name.clone(),
        named: is_named(&m.peer_id, &m.name),
        relation: Relation::Member,
        sync: Some(m),
    }));
    out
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
    /// `(peer id, what to call them)` of whoever shared this folder with us —
    /// `None` for a folder made here. ⛔ **Never in `shared_with`**: our share
    /// back to them is how two-way sync works, not a grant the person gave,
    /// so it gets no role picker and no *Stop sharing* (11-29).
    pub shared_by: Option<(String, String)>,
    /// Everyone the folder is shared with, in authored order, **each with
    /// their own role** (11-29 (b)).
    pub shared_with: Vec<SharedWith>,
    /// `(peer id, what to call them)` for every peer this profile knows and has
    /// **not** shared it with — the picker's options.
    ///
    /// ⚠ Derived by difference from the share's own audience rather than
    /// filtered at the renderer, so the *share* control and the *stop sharing*
    /// list cannot both offer the same peer.
    pub candidates: Vec<(String, String)>,
    /// Which candidate the picker is pointing at.
    pub selected: String,
    /// ⭐ Will the picker invite as *Can edit*? *Can view* otherwise.
    pub invite_edit: bool,
    /// ⭐⭐ The folder is the Files Hub itself: sharing it shares everything at
    /// its top, so an invitation is asked first (11-30).
    pub is_root: bool,
    /// Where in the folder the person is: `""` at its top. Below the top the
    /// panel names the folder sharing is set on and offers no act — a
    /// directory is shared only with its whole folder (F-1).
    pub within: String,
    /// Files and links in the folder, every level — what a share of it hands
    /// over.
    pub files: usize,
    /// An invitation to the whole Files Hub waiting for its yes:
    /// `(their name, Can edit)`.
    pub confirm: Option<(String, bool)>,
}

/// One person a folder is shared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedWith {
    pub peer: String,
    /// What to call them.
    pub name: String,
    /// ⭐ *Can edit* — F-12's versions grant, **theirs**: they may add it to their
    /// files and keep it in sync both ways. `false` is *Can view*.
    pub can_edit: bool,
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

    /// Where an app's grant on it would be rooted — `(folder, path)`, `""` for
    /// a folder itself — or `None` for what no app is granted (an app's own
    /// save, an offer). `B-128` item 2.
    pub fn granted_at(&self) -> Option<(&str, &str)> {
        match self {
            Entry::Folder { id } => Some((id, "")),
            _ => self.in_folder(),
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
    /// ⭐ `B-128` item 2: how many apps the person let open THIS (a grant
    /// rooted here). The row's *Apps* is drawn only when there are some.
    pub apps: usize,
    /// ⭐ A link (FILES A14-1, `B-328` step 1b): its target as written, shown
    /// as text (lossy UTF-8). ⛔ **Never followed** — the row has no open, no
    /// download and no size, because a link has no bytes of its own.
    pub link: Option<String>,
    /// ⭐ `B-372`: the file was changed on both peers and the conflict is open here. Its row links
    /// to the conflict, so a person who finds the file not as they left it is told why, and where
    /// the choice is (operator, 12-12 (b)). `false` for anything not in a synced folder.
    pub conflict: bool,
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
    /// ⭐ `B-232` item 7: *what do you call them?* — the person's own name for
    /// a peer, asked from that peer's row.
    NamePeer { peer: String, shown: String },
    /// ⭐ `B-128` item 2 (HOST-FILES §3): *apps that can open this*, each with
    /// *Remove* — the person sees and takes back what an app was given.
    AppAccess { entry: Entry, name: String },
}

/// One app that can open what an open [`Form::AppAccess`] names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRow {
    /// The app's name as the launcher shows it.
    pub app: String,
    /// It may change it (a write grant), not only read it.
    pub edit: bool,
    /// What *Remove* sends back: `{app_key}|{handle}`.
    pub key: String,
}

/// The *Open with…* list for the file the form names — computed each render,
/// because the apps' declarations arrive as their releases are fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWith {
    /// The file's ending, as matched (`None`: the name has none).
    pub ext: Option<String>,
    pub choices: Vec<OpenChoice>,
    /// Every other app that takes files, view only (`B-243`, `app_fs::others`).
    pub others: Vec<OpenChoice>,
    /// Apps whose release is still being fetched, so whose `x-opens` is unknown.
    pub pending: usize,
}

impl OpenWith {
    /// `B-251`: the other apps wait behind *Try another app…* while a known one
    /// is listed — and only then: with no known app they are the whole answer,
    /// and with no other app there is nothing to reveal.
    pub fn others_collapsed(&self) -> bool {
        !self.choices.is_empty() && !self.others.is_empty()
    }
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
    /// The apps for an open [`Form::AppAccess`].
    pub access: Vec<AccessRow>,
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
        KeptView { folder_id: "f".into(), from_name: String::new(), made_here: false, members, syncing: false, conflicts: vec![], compare: None }
    }
    const CURRENT: Status =
        Status { kept: true, current: true, landed: true, files: 1, held: 1, missing: vec![], why: None, waiting: false, unversioned: false, since: None, failure: None };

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

    /// ⭐ `B-227` slice 3: **`since` is when the state began**, so it survives
    /// a sync that changed the counts or the reason but not the word a person
    /// reads, and resets on one that changed the word.
    #[test]
    fn since_is_kept_while_the_state_lasts_and_reset_when_it_changes() {
        const T0: u64 = 1_764_000_000_000;
        let first = CURRENT.carried_from(None, T0);
        assert_eq!(first.since, Some(T0), "nothing before: the state began now");

        // Still current, one more file: the same state, the same since.
        let grown = Status { files: 2, held: 2, ..CURRENT }.carried_from(Some(&first), T0 + 30_000);
        assert_eq!(grown.since, Some(T0));
        assert_ne!(grown, first, "the counts still write");

        // Away, then away for a different reason: since is the FIRST failure.
        let away = Status { current: false, why: Some("timed out".into()), ..CURRENT }.carried_from(Some(&grown), T0 + 60_000);
        assert_eq!(away.since, Some(T0 + 60_000), "a different word resets it");
        let again = Status { current: false, why: Some("refused".into()), ..CURRENT }.carried_from(Some(&away), T0 + 90_000);
        assert_eq!(again.since, Some(T0 + 60_000));

        // ⛔ A record from before the field keeps no time until its state ends:
        // the state began at a moment nobody recorded, and now is not it.
        let legacy = Status { since: None, ..CURRENT };
        assert_eq!(CURRENT.carried_from(Some(&legacy), T0).since, None);
        assert_eq!(Status { current: false, ..CURRENT }.carried_from(Some(&legacy), T0).since, Some(T0));
    }

    /// The two sentences a person asks *since when* about carry the time;
    /// none of the others invents one.
    #[test]
    fn in_sync_and_unreachable_say_since_when_and_nothing_else_does() {
        let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
        let when = |ms: u64| format!("T{ms}");
        let at = |status: Status| MemberSync { peer_id: "p".into(), name: "Ana".into(), status: Some(status) };
        let current = Status { since: Some(7), ..CURRENT };
        // The row names them, so the line does not (`B-232` item 5).
        assert_eq!(plain(at(current.clone()).sentence(&when)), "In sync since T7");
        let away = Status { current: false, ..current.clone() };
        assert_eq!(plain(at(away).sentence(&when)), "Couldn\u{2019}t reach them since T7");
        // No since: the same sentence, no time.
        assert_eq!(plain(at(CURRENT).sentence(&when)), "In sync");
        for other in [
            Status { kept: false, held: 0, missing: vec!["a.md".into()], ..current.clone() },
            Status { waiting: true, ..current.clone() },
            Status { current: false, unversioned: true, ..current },
        ] {
            let said = plain(at(other).sentence(&when));
            assert!(!said.contains("T7"), "only current and away carry a time: {said}");
            assert!(!said.starts_with("In sync"), "a member with files not here, holding us, or versions off is not in sync: {said}");
        }
        assert_eq!(plain(member("x", None).sentence(&when)), "Not synced yet");
    }

    /// ⭐ `AUDIT-2026-11-30-c` W1: **each pull outcome gets its own sentence, and
    /// *couldn't reach* is said only when nothing answered.** The refusals are
    /// the codes `revision:pull` answers (H-14, `B-362` R4), and the kind
    /// survives the tree. ⛔ The sentence never decides: each row's `why` says
    /// the opposite of its code, so a classifier reading text goes red.
    #[test]
    fn couldnt_reach_is_said_only_when_nothing_answered() {
        use crate::domain::files::{folder_sync::Failure, person_files::{PullOutcome, Refusal}};
        let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
        let coded = |status: u32, code: &str, remote: Option<u32>| {
            PullOutcome::Refused(Refusal {
                why: "status=403 no path to the peer was established".into(),
                status: Some(status),
                code: Some(code.into()),
                remote_status: remote,
                remote_code: remote.map(|_| "capability_denied".into()),
            })
        };
        let cases = [
            (coded(502, "remote_refused", Some(403)), Some(Failure::Refused), "refused"),
            (coded(502, "remote_refused", Some(401)), Some(Failure::Refused), "refused"),
            // The remote answered, with something other than *not granted*.
            (coded(502, "remote_refused", Some(500)), Some(Failure::Failed), "failed"),
            // ⛔ The pull's OWN 403 is this peer refusing itself (KEPT §3p.2): never *they refused*.
            (coded(403, "capability_denied", None), Some(Failure::Failed), "failed"),
            (coded(503, "service_unavailable", None), Some(Failure::Unreachable), "away"),
            (coded(503, "connection_broken", None), Some(Failure::Unreachable), "away"),
            (coded(503, "recv_timeout", None), Some(Failure::Unreachable), "away"),
            (coded(503, "no_open_connection", None), Some(Failure::Unreachable), "away"),
            (coded(502, "protocol_error", None), Some(Failure::Failed), "failed"),
            (coded(502, "incomplete_walk", None), Some(Failure::Failed), "failed"),
            (PullOutcome::Refused(Refusal::here("no device to pull from")), Some(Failure::Failed), "failed"),
            (PullOutcome::RemoteEmpty, Some(Failure::Gone), "gone"),
            (PullOutcome::NothingToBringOver { status: "already_in_sync".into() }, None, "current"),
        ];
        for (pull, kind, word) in cases {
            assert_eq!(Failure::of(&pull, false), kind, "{pull:?}");
            let status = Status { current: kind.is_none(), failure: kind, since: Some(7), ..CURRENT };
            let back = Status::from_entity(&status.to_entity().unwrap()).unwrap();
            assert_eq!(back, status, "the kind did not survive the tree");
            let row = MemberSync { peer_id: "p".into(), name: "Ana".into(), status: Some(back) };
            assert_eq!(row.state(), word, "{pull:?}");
            let said = plain(row.sentence(&|_| "T".into()));
            assert_eq!(said.contains("reach them"), word == "away", "{word}: {said}");
        }
        // Versions off is still its own word, not *gone*.
        assert_eq!(Failure::of(&PullOutcome::RemoteEmpty, true), None);
        // ⛔ A record from before the field still reads as it did.
        assert_eq!(member("x", Some(Status { current: false, ..CURRENT })).state(), "away");
    }

    /// ⭐ *Every file is on this peer* and *not here yet* are the folder's, said
    /// once, never on a row — and never before a sync has run.
    #[test]
    fn the_folders_line_says_what_is_here_once_and_nothing_before_a_sync() {
        let missing = Status { kept: false, held: 1, files: 2, missing: vec!["b.md".into()], ..CURRENT };
        let v = kept(vec![member("x", Some(CURRENT)), member("y", Some(missing))]);
        let line = v.folder_line().expect("a missing file is said");
        assert!(line.contains("b.md") && line.contains('1') && line.contains('2'), "{line}");
        assert_eq!(kept(vec![member("x", Some(CURRENT))]).folder_line().as_deref(), Some("Every file is on this peer."));
        assert_eq!(kept(vec![member("x", None)]).folder_line(), None, "before any sync it claims nothing");
        // ⛔ Not landed from them yet, every file here: no *Not here yet:* with
        // nothing after it, and the row does not say files are to come.
        let unlanded = Status { kept: false, landed: false, current: false, held: 1, files: 1, missing: vec![], ..CURRENT };
        let v = kept(vec![member("x", Some(unlanded))]);
        assert_eq!(v.folder_line(), None);
        assert_eq!(v.members[0].sentence(&|_| String::new()), "Not synced yet");
        let off = Status { current: false, unversioned: true, ..CURRENT };
        assert_eq!(kept(vec![member("x", Some(off))]).folder_line(), None);
    }

    /// ⭐⭐ `B-232` item 5: **one row per person**, from both records. The person
    /// who shared it comes first, then the people it is shared with in authored
    /// order, each carrying their own sync; a member neither record names is
    /// still listed; and nobody is listed twice.
    #[test]
    fn one_row_per_person_joins_who_can_see_it_with_who_it_syncs_with() {
        use super::{people, FolderSharing, Relation, SharedWith};
        let sharing = FolderSharing {
            folder_id: "f".into(),
            label: "Pictures".into(),
            shared_by: Some(("ana".into(), "Ana".into())),
            shared_with: vec![
                SharedWith { peer: "bo".into(), name: "Bo".into(), can_edit: true },
                SharedWith { peer: "cy".into(), name: "Cy".into(), can_edit: false },
            ],
            candidates: vec![],
            selected: String::new(),
            invite_edit: false,
            is_root: false,
            within: String::new(),
            files: 3,
            confirm: None,
        };
        let away = Status { current: false, ..CURRENT };
        let k = kept(vec![member("bo", Some(away)), member("dee", Some(CURRENT)), member("ana", Some(CURRENT))]);
        let rows = people(&sharing, Some(&k));
        let shape: Vec<(&str, Relation, Option<&str>)> =
            rows.iter().map(|p| (p.peer.as_str(), p.relation, p.sync.as_ref().map(MemberSync::state))).collect();
        assert_eq!(
            shape,
            [
                ("ana", Relation::SharedBy, Some("current")),
                ("bo", Relation::SharedWith { can_edit: true }, Some("away")),
                ("cy", Relation::SharedWith { can_edit: false }, None),
                ("dee", Relation::Member, Some("current")),
            ]
        );
        // Ana, Bo and Cy are named; `dee`'s only name is its own id.
        assert_eq!(rows.iter().map(|p| p.named).collect::<Vec<_>>(), [true, true, true, false]);
        let short = crate::base::ids::short_pid("ana");
        let unnamed = FolderSharing { shared_by: Some(("ana".into(), short)), ..sharing.clone() };
        assert!(!people(&unnamed, None)[0].named, "a short id is not a name, so the row asks for one");
        // Not synced at all: the same people, no sync lines.
        assert!(people(&sharing, None).iter().all(|p| p.sync.is_none()));
        assert_eq!(people(&sharing, None).len(), 3);
    }

    #[test]
    fn since_survives_the_record_and_a_record_without_it_reads_none() {
        let with = Status { since: Some(1_764_000_000_000), ..CURRENT };
        let back = Status::from_entity(&with.to_entity().expect("encodes")).expect("decodes");
        assert_eq!(back, with);
        let back = Status::from_entity(&CURRENT.to_entity().expect("encodes")).expect("decodes");
        assert_eq!(back.since, None, "absent on the wire, absent on the read");
    }

    #[test]
    fn away_only_when_no_member_answered_and_none_before_any_sync() {
        let away = Status { current: false, ..CURRENT };
        assert_eq!(kept(vec![member("x", Some(away.clone())), member("y", None)]).state(), "away");
        assert_eq!(kept(vec![member("x", None)]).state(), "none");
    }
}

#[cfg(test)]
mod open_with_tests {
    use super::{OpenChoice, OpenWith};

    fn app(n: &str) -> OpenChoice {
        OpenChoice { selection: n.into(), name: n.into(), edit: false, launch: None }
    }
    fn list(choices: &[&str], others: &[&str]) -> OpenWith {
        OpenWith {
            ext: Some("txt".into()),
            choices: choices.iter().map(|n| app(n)).collect(),
            others: others.iter().map(|n| app(n)).collect(),
            pending: 0,
        }
    }

    /// `B-251`: the other apps are behind *Try another app…* exactly when a known
    /// app is listed AND there is another to reveal.
    #[test]
    fn other_apps_wait_behind_a_toggle_only_beside_a_known_one() {
        assert!(list(&["editor"], &["viewer"]).others_collapsed(), "beside a known app");
        assert!(!list(&[], &["viewer"]).others_collapsed(), "no known app: they are the answer");
        assert!(!list(&["editor"], &[]).others_collapsed(), "nothing to reveal: no empty toggle");
    }
}
