//! **Repositories** — browse a peer's repositories (`B-374`, `APP-CONVENTION-REPOS`): its catalog, a
//! repository's versions with who made each, its files a folder at a time, and a file, coloured by
//! its language. Mostly a reader, as the operator framed it (12-13 (c)).
//!
//! ⭐ **Any peer, live, the way a feed or a site is read**: this device, the native peer, or any peer
//! this one is connected to. Every read is a typed op in an `entity-sdk-*` crate, the SAME the `repo`
//! verb calls (`read` for the catalog, head and log; `live::file_bytes` for a file, through the file).
//!
//! ⭐ **And any peer that publishes statically** (REPOS §13.1, `B-374`): a peer this deployment's origin
//! registry names (`origins::list_origins`) is read from its published origin when it is not reachable
//! live (DX §6.2's order: live first). The same `read` ops, over the signed root
//! (`entity_sdk_feed::origin::OriginFeedSource`), and a version from the content route
//! (`bundle::version_files_in`), so a published repository is browsed as a live one is. The window
//! says which source answered (workflow C6). A static origin answers no listing, and §13a's listing
//! records have no writer yet, so ⭐ a published version is listed from its trie alone
//! (`bundle::version_bindings_in`, `B-450`) and a file's entry read when it is shown.
//!
//! ⛔ **A folder at a time, never the whole version** (operator 12-15: *"wtf do you load every file
//! in one fell swoop"*). The head's files are bound in the publisher's tree under the repository's
//! prefix, so a folder is one `system/tree` listing (`remote_read::list_children_at`) and a file is one
//! read of its entry, exactly as Files reads a shared folder. Measured before: entity-apps' 6,651
//! entries were fetched before anything drew, and drawn as one table, 918 ms a redraw — every window
//! froze with it, the terminal included. ⚠ An OLDER version is bound nowhere, so it is still
//! fetched whole (`live::fetch_version`); only one folder of it is drawn.
//!
//! ⭐ **An editor's shape** (operator 12-15 (b): *"a split panel … the directory's on the left and
//! then it would open up"*): the folders a person opened, as a tree beside the file, each read
//! when it is first opened ([`Opened::folders`]); the README is opened with the repository, so it
//! does not open on an empty pane.
//!
//! The window holds only what it was answered, and which repository, version, folder and file the
//! person picked (`D29`: a working copy of answers, nothing a person expects back).
//!
//! Committing is not here: a directory is committed on the peer whose disk holds it (`repo create` /
//! `repo commit`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use entity_hash::Hash;
use entity_local_files::BundleEntry;
use entity_sdk_repos::bundle::VersionFiles;
use entity_sdk_repos::read::LogView;
use entity_sdk_repos::source::{Side, Source};
use entity_sdk_repos::records::{CatalogRow, Repo, RepoId};

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::action::Action;
use crate::shell::windowing::act::act;
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

/// The durable spawn/lookup key.
pub const TYPE_NAME: &str = "Repositories"; // i18n-ignore — identity key; display via window.repositories

/// Whose repositories. `value`: a peer id.
pub const WHOSE_EVENT: &str = "repos_whose";
/// Open a repository. `value`: its id, or `""` for the list of them.
pub const OPEN_EVENT: &str = "repos_open";
/// Show a version. `value`: its hash, hex.
pub const VERSION_EVENT: &str = "repos_version";
/// Open or close a folder in the tree. `value`: its path in the version, ending in `/`.
pub const FOLDER_EVENT: &str = "repos_folder";
/// Show a file. `value`: its path in the version.
pub const FILE_EVENT: &str = "repos_file";
/// Compare the version shown with another. `value`: its hash, hex, or `""` to stop comparing.
pub const COMPARE_EVENT: &str = "repos_compare";
/// Read everything shown again (another peer's repository changes with no signal here).
pub const REFRESH_EVENT: &str = "repos_refresh";
/// Build the version shown on the repository's peer, from its build file (`B-381`). No value.
pub const BUILD_EVENT: &str = "repos_build";
/// ⭐ Have this device's B keep the repository shown, as its publisher's (`B-408`).
pub const KEEP_EVENT: &str = "repos_keep";
/// Draw more of a list in the tree (12-21: *"almost anything that's not paged needs to be paged"*):
/// `value` is a folder's key (`""`, or ending in `/`) or [`CHANGES_LIST`].
pub const MORE_EVENT: &str = "repos_more";
/// Wrap long lines in the file viewer, or let them scroll sideways. `value`: `"on"` or `"off"`.
pub const WRAP_EVENT: &str = "repos_wrap";

/// ⭐ **The file viewer's kept state** (operator 12-23: wrapping *"should be up to the user"*): one
/// record, `{ "wrap": bool }`, read on every draw and written when the person presses the toggle. No
/// field holds it (D29): absent, lines scroll sideways. It is view state, so it lives in the
/// workspace, beside the windows' own (`app_paths::repos_viewer_state_path`).
pub const CODE_VIEW_TYPE: &str = "app/entity-browser/code-view"; // i18n-ignore — a type tag

pub fn viewer_state_path(me: &str) -> String {
    crate::app_paths::repos_viewer_state_path(crate::app_paths::APP_ID, me)
}

/// Does the person have long lines wrap. Absent or unreadable: no.
pub fn wraps(peers: &Peers, me: &str) -> bool {
    peers.get_entity(me, &viewer_state_path(me)).map(|e| wrap_of(&e)).unwrap_or(false)
}

pub fn wrap_of(entity: &entity_entity::Entity) -> bool {
    if entity.entity_type != CODE_VIEW_TYPE {
        return false;
    }
    let Ok(value) = ciborium::from_reader::<entity_ecf::Value, _>(entity.data.as_slice()) else { return false };
    value
        .as_map()
        .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("wrap")).and_then(|(_, v)| v.as_bool()))
        .unwrap_or(false)
}

pub fn code_view_entity(wrap: bool) -> Result<entity_entity::Entity, String> {
    let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(entity_ecf::text("wrap"), entity_ecf::Value::Bool(wrap))]));
    entity_entity::Entity::new(CODE_VIEW_TYPE, data).map_err(|e| e.to_string())
}

/// The changed paths' list name in [`Opened::pages`]: neither `""` nor ending in `/`, so it is no
/// folder's.
pub const CHANGES_LIST: &str = "changes";

/// A file larger than this is not drawn in the viewer: named, with its size.
pub const VIEW_LIMIT: usize = 2 * 1024 * 1024;

/// One answer, as the window holds it: the four states a list surface draws (S5).
#[derive(Debug, Clone, PartialEq)]
pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// A file as the viewer shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Text(String),
    /// Not UTF-8, or a NUL in its first 8 KiB: named with its size, never drawn as text.
    Binary(usize),
    /// Over [`VIEW_LIMIT`].
    TooLarge(usize),
    /// Two versions of a file too far apart to compare line by line (`diff::MAX_EDITS`).
    TooDifferent,
    /// A link (§2.2): never followed.
    Link(String),
    /// ⛔ **A side only an older version names, which the peer read live did not serve** (operator
    /// 12-15 (d): every `~` and `-` in a compare read *"the holder did not serve these bytes"*). A
    /// peer with REPOS Am. 9 serves any version's file (`get-version-request`, 13f.1), so this is
    /// what a peer without it answers, or one that never admitted those bytes (13f.2). Carries the
    /// current side's text when there is one, so a changed file still shows what it is now.
    OlderNotServed(Option<String>),
}

/// ⭐ **Which side of a change a peer read live serves without Am. 9**: the one its head binds at the
/// path. Asked only after the version road was refused (`Road::diff`).
/// `head` is the blob the head names there (`None`: the head has no file there). A side that is
/// absent (an added file's `from`, a removed one's `to`) needs nothing served.
pub fn unserved_live(side: Option<Hash>, head: Option<Hash>) -> bool {
    side.is_some() && side != head
}

impl Shown {
    pub fn of(bytes: Vec<u8>) -> Shown {
        if bytes.len() > VIEW_LIMIT {
            return Shown::TooLarge(bytes.len());
        }
        let len = bytes.len();
        if bytes[..len.min(8192)].contains(&0) {
            return Shown::Binary(len);
        }
        match String::from_utf8(bytes) {
            Ok(text) => Shown::Text(text),
            Err(_) => Shown::Binary(len),
        }
    }
}

/// One thing in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub name: String,
    pub folder: bool,
}

/// The repository open in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub id: RepoId,
    pub repo: Load<Repo>,
    /// The version its default branch names (§3.2).
    pub head: Option<Hash>,
    pub log: Load<Option<LogView>>,
    /// The version shown: the head until another is picked.
    pub version: Option<Hash>,
    /// An older version's files, fetched whole: no tree binds them. `None` on the head, and on any
    /// version read from a publication, which is [`Opened::listed`].
    pub whole: Option<Load<VersionFiles>>,
    /// ⭐ **A published version's paths, from its trie alone** (`B-450`; the operator, 12-22: *"I click
    /// on a repo, it goes to loading … takes forever"*): each folder is cut from it, and a file's entry
    /// is read when the file is shown. It was read whole, one request per file, one after another —
    /// ~1,700 before entity-core-rust's first folder drew. `None` when read live.
    pub listed: Option<Load<entity_sdk_repos::bundle::VersionBindings>>,
    /// ⭐ **Each folder read so far**, keyed `""` (the top) or ending in `/`, folders first. A folder
    /// is read when it is first opened and kept while the version is shown.
    pub folders: BTreeMap<String, Load<Vec<Child>>>,
    /// The folders open in the tree. The top is always open.
    pub expanded: BTreeSet<String>,
    /// How much of each list in the tree is drawn: a folder's children by the folder's key, the
    /// changed paths by [`CHANGES_LIST`] (`crate::shell::views::paging`). A folder of a vendored
    /// tree holds hundreds.
    pub pages: crate::shell::views::paging::Pages,
    /// The file open beside the tree.
    pub file: Option<(String, Load<Shown>)>,
    /// ⭐ **Comparing the version shown with another** (operator 12-15 (c): *"diff between two versions
    /// would be useful"*): the paths that differ (`entity_sdk_repos::diff::between`), and a changed
    /// file opened as its line diff.
    pub compare: Option<Compare>,
    /// ⭐ **A build of the version shown, asked from here** (`B-381`): one `build` on the repository's
    /// peer, which walks it (`entity_sdk_builds_handler::build`); or, when this device's B keeps it,
    /// on B (`B-408`).
    pub build: Option<Building>,
    /// ⭐ **Whether this device's B keeps it** (`B-408`, K-6): another publisher's repository, kept on B
    /// as theirs, which B then builds. `None`: nothing to ask (this device's own, or no B).
    pub kept: Option<Keeping>,
}

/// Another publisher's repository and this device's B (`B-408`): read from B's own declaration.
#[derive(Debug, Clone, PartialEq)]
pub enum Keeping {
    /// Being read from `keeper`.
    Reading { keeper: String },
    NotKept { keeper: String },
    /// *Keep* pressed: the call is in flight.
    Asking { keeper: String },
    /// `keeper` keeps it: B makes the copy and keeps it current, and builds it there.
    Kept { keeper: String },
    Failed { keeper: String, why: String },
}

impl Keeping {
    pub fn keeper(&self) -> &str {
        match self {
            Keeping::Reading { keeper }
            | Keeping::NotKept { keeper }
            | Keeping::Asking { keeper }
            | Keeping::Kept { keeper }
            | Keeping::Failed { keeper, .. } => keeper,
        }
    }

    /// The host a build of it goes to: the keeper, once it keeps it.
    pub fn builds_on(&self) -> Option<&str> {
        matches!(self, Keeping::Kept { .. }).then(|| self.keeper())
    }
}

/// A build asked from this window, as far as it has got.
#[derive(Debug, Clone, PartialEq)]
pub enum Building {
    Starting,
    /// ⭐ **The host accepted it and walks it**: its record as last read, followed while it walks
    /// ([`follow_build`]). Closing this window stops nothing.
    OnHost(Box<entity_sdk_builds_handler::Started>),
    /// The version holds no `.entity/build.toml`.
    NoBuildFile,
    /// The host answered `403`: it serves no builds, or does not let this device build. Said as
    /// that, never as `403 capability_denied` (12-16 (j): a B whose `config.toml` names no runner
    /// serves no `host/workload`, and the press said only the status).
    Refused,
    Failed(String),
}

impl Opened {
    /// ⭐ **Whether the version shown may hold a build file**, from what has been read: an older
    /// version's files name it; the head's top folder names `.entity/`, and what is inside is the
    /// build's to find out (a version without the file is answered as such, never guessed at).
    pub fn may_build(&self) -> bool {
        let dir = entity_sdk_repos::build::BUILD_FILE.split('/').next().unwrap_or_default();
        match (&self.whole, self.folders.get("")) {
            (Some(Load::Ready(v)), _) => v.entries.contains_key(entity_sdk_repos::build::BUILD_FILE),
            (None, Some(Load::Ready(top))) => top.iter().any(|c| c.folder && c.name == dir),
            _ => false,
        }
    }
}

/// The version compared against, and what differs between it and the version shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Compare {
    pub against: Hash,
    /// `against`'s files, then the shown version's, each read whole.
    pub sides: (Load<VersionFiles>, Load<VersionFiles>),
}

impl Compare {
    /// The paths that differ, once both sides are read.
    pub fn changes(&self) -> Option<BTreeMap<String, entity_sdk_repos::diff::Change>> {
        match &self.sides {
            (Load::Ready(a), Load::Ready(b)) => Some(entity_sdk_repos::diff::between(a, b)),
            _ => None,
        }
    }
}

/// What the window shows. One peer's repositories at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub whose: String,
    /// The origin `whose` is read from, when it is read from its publication; `None`: live.
    pub origin: Option<String>,
    pub catalog: Load<Option<Vec<CatalogRow>>>,
    pub opened: Option<Opened>,
    /// ⭐ **How many repositories each publisher in the picker lists** (`B-450`; the operator, 12-22:
    /// *"I have to click through every peer … I can't tell the number"*): each catalog read once when
    /// the window opens and on Refresh, so the picker says it and leads with the ones that have some.
    pub counts: BTreeMap<String, Load<usize>>,
}

pub struct ReposWindow {
    window_id: WindowId,
    /// The system peer: the reader every read is made as.
    peer_id: String,
    watch: WindowWatch,
    state: Rc<RefCell<State>>,
    /// The viewer, kept across redraws (`crate::shell::dom::codemirror`).
    #[cfg(target_arch = "wasm32")]
    view: Rc<RefCell<Option<crate::shell::dom::repos::Viewer>>>,
    /// ⭐ The grant this page held on the peer shown when it was last read (`grant_follower`): a
    /// changed one reads its repositories again (AUDIT-2026-12-17-a).
    seen_grant: Option<String>,
    /// The person picked whose repositories to show, or a link aimed the window: it is never moved.
    picked: bool,
}

/// ⭐ **Whose repositories this window can show**: this device first, then each native peer this
/// device manages, then every peer it is connected to. Derived, never kept.
pub fn publishers(peers: &Peers, system_pid: &str) -> Vec<(String, Whose)> {
    let mut out = vec![(system_pid.to_string(), Whose::ThisDevice)];
    for host in crate::adapters::desktop::device_authorizations::managed_peers(peers, system_pid) {
        if !out.iter().any(|(p, _)| *p == host) {
            out.push((host, Whose::NativePeer));
        }
    }
    for remote in crate::adapters::connectivity::connections::read_connected(peers) {
        if !out.iter().any(|(p, _)| *p == remote) {
            out.push((remote, Whose::Connected));
        }
    }
    // A peer that publishes, where this host can fetch (the page; natively there is no reader).
    if entity_sdk_port::port::HostPeer::bytes(&peers.folder_peer(system_pid)).is_some() {
        for (peer, _) in crate::domain::content_site::origins::list_origins(peers, system_pid) {
            if !out.iter().any(|(p, _)| *p == peer) {
                out.push((peer, Whose::Published));
            }
        }
    }
    out
}

/// How a publisher is named in the picker (S6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    ThisDevice,
    NativePeer,
    Connected,
    /// Read from its published origin.
    Published,
}

/// ⭐ **The peer that publishes on the origin this page was loaded from** (`B-450`): the origin
/// registry's row whose origin is this page's own (`""`, `self`, or this origin spelled out). Derived
/// from the rows the deployment wrote, never from `home_site`, which the person may change.
/// Natively there is no page origin: `None`.
#[cfg(target_arch = "wasm32")]
pub fn served_here(peers: &Peers, system_pid: &str) -> Option<String> {
    let here = crate::shell::deployment_config::same_origin()?;
    crate::domain::content_site::origins::list_origins(peers, system_pid)
        .into_iter()
        .find(|(_, origin)| crate::shell::deployment_config::expand_origin(origin).as_deref() == Some(here.as_str()))
        .map(|(peer, _)| peer)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn served_here(_peers: &Peers, _system_pid: &str) -> Option<String> {
    None
}

/// ⭐ **The picker's order** (`B-450`): the peer this origin serves first unless it lists none, then
/// every peer known to list some, then the ones not read yet or not readable, then the ones that list
/// none — each group in [`publishers`]' order. A refusal is not *none*, so it is never sorted last.
pub fn ordered(
    whose: Vec<(String, Whose)>,
    counts: &BTreeMap<String, Load<usize>>,
    here: Option<&str>,
) -> Vec<(String, Whose)> {
    let rank = |pid: &str| match counts.get(pid) {
        Some(Load::Ready(0)) => 3,
        _ if Some(pid) == here => 0,
        Some(Load::Ready(_)) => 1,
        _ => 2,
    };
    let mut out = whose;
    out.sort_by_key(|(pid, _)| rank(pid));
    out
}

/// ⭐ **Where a window that opened on an empty device goes** (`B-450`): this device listed no
/// repositories, so the first peer in the picker's order that lists some. `None`: stay.
pub fn better_start(
    whose: Vec<(String, Whose)>,
    counts: &BTreeMap<String, Load<usize>>,
    here: Option<&str>,
    system_pid: &str,
) -> Option<String> {
    if counts.get(system_pid) != Some(&Load::Ready(0)) {
        return None;
    }
    ordered(whose, counts, here)
        .into_iter()
        .find(|(pid, _)| matches!(counts.get(pid), Some(Load::Ready(n)) if *n > 0))
        .map(|(pid, _)| pid)
}

/// **The records `whose` is read through**: live over `d`, or from its publication at `origin`.
/// `None`: published, and this host has no reader (natively there is none); `Some(Err)`: a publisher
/// whose id does not carry its key, so its tree could not be verified.
fn records_of(
    peers: &Peers,
    system_pid: &str,
    d: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    whose: &str,
    origin: Option<String>,
) -> Option<Result<Source, String>> {
    let Some(origin) = origin else {
        return Some(Ok(Source::Live(entity_sdk_repos::live::source(d, whose))));
    };
    let bin = entity_sdk_port::port::HostPeer::bytes(&peers.folder_peer(system_pid))?;
    Some(entity_sdk_repos::source::Published::new(&origin, whose, bin).map(Source::Published))
}

/// A catalog read, as the picker counts it: no catalog is none, a refusal is not.
fn count_of<C, E: std::fmt::Display>(read: Result<Option<(C, Vec<CatalogRow>)>, E>) -> Load<usize> {
    match read {
        Ok(c) => Load::Ready(c.map_or(0, |(_, rows)| rows.len())),
        Err(e) => Load::Failed(e.to_string()),
    }
}

/// Where `repo`'s files are bound on `whose`: the versioned prefix as a directory
/// (`entity_sdk_repos::bundle::prefix_dir`, which the crate keeps to itself).
fn root_of(whose: &str, repo: &Repo) -> String {
    format!("/{whose}/{}/", repo.prefix.trim_matches('/'))
}

/// ⭐ **The children of `folder` in a version held whole**: each name once, folders first. Pure, so
/// an older version is drawn a folder at a time as the head is.
pub fn children_of<V>(entries: &BTreeMap<String, V>, folder: &str) -> Vec<Child> {
    let mut out: Vec<Child> = Vec::new();
    for rel in entries.keys() {
        let Some(rest) = rel.strip_prefix(folder) else { continue };
        if rest.is_empty() {
            continue;
        }
        let (name, folder) = match rest.split_once('/') {
            Some((name, _)) => (name, true),
            None => (rest, false),
        };
        match out.iter_mut().find(|c| c.name == name) {
            Some(c) => c.folder |= folder,
            None => out.push(Child { name: name.to_string(), folder }),
        }
    }
    sorted(out)
}

/// Folders first, then by name.
fn sorted(mut children: Vec<Child>) -> Vec<Child> {
    children.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.cmp(&b.name)));
    children
}

/// The children of a listing: a child with something under it is a folder (§2.2 binds a directory's
/// own entry beside what it holds, so `bound` says nothing).
fn children_of_listing(listing: Vec<entity_sdk_dispatch::remote_read::ListingChild>) -> Vec<Child> {
    sorted(listing.into_iter().map(|c| Child { name: c.name, folder: c.has_children }).collect())
}

impl ReposWindow {
    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, _peer_id, pm| {
                let sys = pm.system_peer_id().to_string();
                let mut window = ReposWindow {
                    window_id: id,
                    peer_id: sys.clone(),
                    watch: WindowWatch::new(),
                    state: Rc::new(RefCell::new(State {
                        whose: sys.clone(),
                        origin: None,
                        catalog: Load::Loading,
                        opened: None,
                        counts: BTreeMap::new(),
                    })),
                    #[cfg(target_arch = "wasm32")]
                    view: Rc::new(RefCell::new(None)),
                    seen_grant: None,
                    picked: false,
                };
                // This device's repositories change by its own writes; the native peers it manages
                // come and go by their ledger. Another peer's repositories change with no signal
                // here: Refresh reads them again.
                pm.watch_prefix(&mut window.watch, &sys, format!("/{sys}/app/repos/"));
                // The viewer's settings: primed, so a draw reads them on the Worker arm too (`D27`).
                pm.watch_prefix(&mut window.watch, &sys, viewer_state_path(&sys));
                pm.watch_prefix(
                    &mut window.watch,
                    &sys,
                    crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys),
                );
                // The peers it is connected to, which the picker offers: primed here, so the read
                // answers on the Worker arm too (`D27`).
                pm.watch_prefix(
                    &mut window.watch,
                    &sys,
                    crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys),
                );
                // …and what this page holds on each: a changed grant reads again (`tick`).
                pm.watch_prefix(&mut window.watch, &sys, crate::app_paths::held_grants_prefix(crate::app_paths::APP_ID, &sys));
                window.load_catalog(pm);
                window.count_all(pm);
                // A publisher known only from the deployment is named by its registry (`B-450`).
                let dirty = window.watch.flag();
                crate::shell::registry_names::start_pass(pm, Some(id), move || dirty.mark());
                Box::new(window)
            },
        }
    }

    /// The road every read takes: the system peer's handle, and the publisher's records over it, live
    /// or from its publication.
    /// The system peer's handle: the reader every read is made as.
    fn reader(&self, peers: &Peers) -> Option<crate::adapters::entity::dispatch_handle::DispatchHandle> {
        peers.dispatch_handle(&self.peer_id)
    }

    fn road(&self, peers: &Peers) -> Option<Road> {
        let d = self.reader(peers)?;
        let (whose, origin) = {
            let s = self.state.borrow();
            (s.whose.clone(), s.origin.clone())
        };
        let records = match records_of(peers, &self.peer_id, &d, &whose, origin)? {
            Ok(records) => records,
            Err(why) => {
                self.state.borrow_mut().catalog = Load::Failed(why);
                return None;
            }
        };
        Some(Road { records, d, whose, state: self.state.clone(), dirty: self.watch.flag() })
    }

    /// ⭐ **Count every publisher's repositories** (`B-450`), each over the road [`Self::pick`] would
    /// take to it: one catalog read each, landing as it answers.
    fn count_all(&mut self, peers: &Peers) {
        let Some(d) = self.reader(peers) else { return };
        let all = publishers(peers, &self.peer_id);
        for (pid, w) in all {
            let origin = (w == Whose::Published)
                .then(|| crate::domain::content_site::origins::get_origin(peers, &self.peer_id, &pid))
                .flatten();
            let (state, dirty) = (self.state.clone(), self.watch.flag());
            let records = match records_of(peers, &self.peer_id, &d, &pid, origin) {
                Some(Ok(r)) => r,
                Some(Err(why)) => {
                    state.borrow_mut().counts.insert(pid, Load::Failed(why));
                    continue;
                }
                None => continue,
            };
            state.borrow_mut().counts.insert(pid.clone(), Load::Loading);
            act(async move { entity_sdk_repos::read::catalog(&records).await }, move |read| {
                state.borrow_mut().counts.insert(pid, count_of(read));
                dirty.mark();
            });
        }
        self.watch.mark_dirty();
    }

    fn load_catalog(&mut self, peers: &Peers) {
        self.state.borrow_mut().catalog = Load::Loading;
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        let (state, dirty, whose) = (r.state.clone(), r.dirty.clone(), r.whose.clone());
        let live = (!r.published()).then(|| r.d.clone());
        let records = r.records;
        act(async move { entity_sdk_repos::read::catalog(&records).await }, move |read| {
            {
                let mut s = state.borrow_mut();
                if s.whose != whose {
                    return;
                }
                s.catalog = match read {
                    Ok(c) => Load::Ready(c.map(|(_, rows)| rows)),
                    Err(e) => Load::Failed(e.to_string()),
                };
                let n = match &s.catalog {
                    Load::Ready(rows) => Load::Ready(rows.as_ref().map_or(0, Vec::len)),
                    Load::Failed(e) => Load::Failed(e.clone()),
                    Load::Loading => Load::Loading,
                };
                s.counts.insert(whose.clone(), n);
            }
            dirty.mark();
            if let Some(d) = live {
                reread_while_settling(d, whose, Rc::downgrade(&state), dirty, SETTLE_REREADS);
            }
        });
    }

    fn open(&mut self, peers: &Peers, id: RepoId) {
        self.state.borrow_mut().opened = Some(Opened {
            id: id.clone(),
            repo: Load::Loading,
            head: None,
            log: Load::Loading,
            version: None,
            whole: None,
            listed: None,
            folders: BTreeMap::new(),
            expanded: BTreeSet::new(),
            pages: Default::default(),
            file: None,
            compare: None,
            build: None,
            kept: None,
        });
        self.watch.mark_dirty();
        let keeper = self.keeper(peers);
        let Some(r) = self.road(peers) else { return };
        let (records, asked) = (r.records.clone(), id.clone());
        act(async move { entity_sdk_repos::read::repo(&records, &asked).await }, move |read| {
            let repo = match read {
                Ok(Some(repo)) => repo,
                Ok(None) => return r.set(&id, |o| o.repo = Load::Failed(String::new())),
                Err(e) => return r.set(&id, |o| o.repo = Load::Failed(e.to_string())),
            };
            r.set(&id, |o| o.repo = Load::Ready(repo.clone()));
            r.log(&id);
            if let Some(keeper) = keeper {
                r.read_kept(&id, &repo, keeper);
            }
            r.head(&id, repo);
        });
    }

    /// **Show `whose`'s repositories**: live when this peer reaches it, else from its publication (DX
    /// §6.2's order), else live anyway, so the refusal says why.
    fn pick(&mut self, peers: &Peers, whose: &str) {
        self.seen_grant = crate::adapters::connectivity::grant_follower::held_token(peers, &self.peer_id, whose);
        let live = publishers(peers, &self.peer_id).iter().any(|(p, w)| p == whose && *w != Whose::Published);
        let origin = (!live).then(|| crate::domain::content_site::origins::get_origin(peers, &self.peer_id, whose)).flatten();
        let no_road = !live && origin.is_none();
        {
            let mut s = self.state.borrow_mut();
            s.whose = whose.to_string();
            s.origin = origin;
            s.opened = None;
            // ⛔ **No road is not *none*, and not *Loading…* either** (arch `-23-b` BR-23b-2): not live here and
            // published at no origin this app knows, the live read waits on a peer nothing can reach. Said at
            // once, with whom; a connection or a registry lookup later is a new pick.
            if no_road {
                let peer = crate::shell::views::display_name(peers, whose);
                s.catalog = Load::Failed(crate::i18n::t("repos.no_road", &[("peer", &peer)]));
            }
        }
        if no_road {
            self.watch.mark_dirty();
            return;
        }
        self.load_catalog(peers);
    }

    /// The open repository, its id and record, when it has been read.
    fn opened_repo(&self) -> Option<(RepoId, Repo)> {
        let s = self.state.borrow();
        let o = s.opened.as_ref()?;
        let Load::Ready(repo) = &o.repo else { return None };
        Some((o.id.clone(), repo.clone()))
    }

    fn show_version(&mut self, peers: &Peers, v: Hash) {
        let Some((id, repo)) = self.opened_repo() else { return };
        let head = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.opened.as_mut() else { return };
            o.version = Some(v);
            o.file = None;
            o.compare = None;
            o.build = None;
            o.folders.clear();
            o.expanded.clear();
            o.pages.reset();
            o.whole = if o.head == Some(v) { None } else { Some(Load::Loading) };
            o.listed = None;
            o.head == Some(v)
        };
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        if r.published() {
            r.listing(&id, repo, v);
        } else if head {
            r.list(&id, &repo, String::new());
        } else {
            set_opened(&self.state, &id, |o| o.whole = Some(Load::Loading));
            r.whole(&id, repo, v);
        }
    }

    /// ⭐ **The B that would keep the repository shown** (`B-408`): the first native peer this device
    /// manages, when the publisher shown is neither this device nor one of its own peers. `None`:
    /// nothing to keep it on, or nothing to keep.
    fn keeper(&self, peers: &Peers) -> Option<String> {
        let whose = self.state.borrow().whose.clone();
        let all = publishers(peers, &self.peer_id);
        let own = all.iter().any(|(p, w)| *p == whose && matches!(w, Whose::ThisDevice | Whose::NativePeer));
        if own {
            return None;
        }
        all.into_iter().find(|(p, w)| *w == Whose::NativePeer && *p != whose).map(|(p, _)| p)
    }

    /// ⭐ **Keep the repository shown on this device's B, as its publisher's** (`B-408`):
    /// `entity_sdk_repos::kept::ask_to_keep`; B's duty then makes the copy when it can reach the
    /// publisher, and keeps it current. A keep grants nothing (§7.2).
    fn keep(&mut self, peers: &Peers) {
        let Some((id, repo)) = self.opened_repo() else { return };
        let Some(keeper) = self.state.borrow().opened.as_ref().and_then(|o| o.kept.as_ref()).map(|k| k.keeper().to_string())
        else {
            return;
        };
        let Some(r) = self.road(peers) else { return };
        set_opened(&self.state, &id, |o| o.kept = Some(Keeping::Asking { keeper: keeper.clone() }));
        self.watch.mark_dirty();
        let (d, whose) = (r.d.clone(), r.whose.clone());
        let on = keeper.clone();
        act(
            // ⛔ By the call alone: the manager writes nothing in B's own namespace (§7b), so B is not told
            // where a publication is; it copies when it reaches the publisher, or knows its origin
            // (AR-18c-7). The keep names the repository's `{H}` (keep §9.1).
            async move { entity_sdk_repos::kept::ask_to_keep(&d, &on, &whose, &repo, None).await },
            move |done| {
                r.set(&id, |o| {
                    o.kept = Some(match done {
                        Ok(()) => Keeping::Kept { keeper },
                        Err(why) => Keeping::Failed { keeper, why: why.to_string() },
                    })
                });
            },
        );
    }

    /// ⭐ **Build the version shown on the repository's peer** (`B-381`): one `build`
    /// (`entity_sdk_builds_handler::build`), which the host checks against this device's own grant,
    /// answers at once and walks itself (browser-rust `AUDIT-2026-12-17-h` §3). Each press is its own
    /// build: a fresh key. The window follows the record the host writes ([`follow_build`]); closing
    /// it or reloading stops nothing (it did when the walk ran here, 12-16 (j)).
    fn build(&mut self, peers: &Peers) {
        let Some((id, repo)) = self.opened_repo() else { return };
        let Some(version) = self.state.borrow().opened.as_ref().and_then(|o| o.version) else { return };
        let Some(r) = self.road(peers) else { return };
        // ⭐ Kept on this device's B: built there, from its copy (`B-408`). Else on the publisher's own
        // peer, which a publication has none of.
        let kept_on = self.state.borrow().opened.as_ref().and_then(|o| o.kept.as_ref()).and_then(|k| k.builds_on().map(str::to_string));
        if r.published() && kept_on.is_none() {
            return;
        }
        set_opened(&self.state, &id, |o| o.build = Some(Building::Starting));
        self.watch.mark_dirty();
        let host = kept_on.clone().unwrap_or_else(|| r.whose.clone());
        // Whose address the host holds it at: the publisher's, kept there or its own (Am. 6 §15.2).
        let whose = r.whose.clone();
        let d = r.d.clone();
        // An open Builds window on this host watches for the new runs and follows them.
        crate::shell::views::builds::pressed(&host);
        let key = entity_sdk_process::client::fresh_key("window");
        let on = host.clone();
        act(
            async move { entity_sdk_builds_handler::build(&d, &on, &whose, &repo, &version, &key).await },
            move |done| {
                let building = match done {
                    Ok(s) => Building::OnHost(Box::new(s)),
                    Err(e) if no_build_file(&e) => Building::NoBuildFile,
                    Err(e) if serves_no_builds(&e) => Building::Refused,
                    Err(e) => Building::Failed(e.to_string()),
                };
                let walking = walking_at(&building, &host);
                // Only while the same version is still shown.
                r.set(&id, |o| {
                    if o.version == Some(version) {
                        o.build = Some(building);
                    }
                });
                if let Some(at) = walking {
                    // An open Builds window follows the same record (`B-406`).
                    crate::shell::views::builds::started(&host, &at);
                    follow_build(r, host, id, version, at);
                }
            },
        );
    }

    /// Open a folder in the tree, reading it the first time; or close it.
    fn toggle_folder(&mut self, peers: &Peers, folder: String) {
        if folder.is_empty() {
            return;
        }
        let Some((id, repo)) = self.opened_repo() else { return };
        let read = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.opened.as_mut() else { return };
            if !o.expanded.remove(&folder) {
                o.expanded.insert(folder.clone());
            }
            if !o.expanded.contains(&folder) || o.folders.contains_key(&folder) {
                false
            } else if let Some(Load::Ready(f)) = &o.whole {
                let listing = children_of(&f.entries, &folder);
                o.folders.insert(folder.clone(), Load::Ready(listing));
                false
            } else if let Some(Load::Ready(l)) = &o.listed {
                let listing = children_of(&l.bindings, &folder);
                o.folders.insert(folder.clone(), Load::Ready(listing));
                false
            } else {
                o.whole.is_none() && o.listed.is_none()
            }
        };
        self.watch.mark_dirty();
        if read {
            if let Some(r) = self.road(peers) {
                r.list(&id, &repo, folder);
            }
        }
    }

    /// Compare the version shown with `against`: both read whole, from wherever this publisher is read.
    fn compare(&mut self, peers: &Peers, against: Option<Hash>) {
        let Some((id, repo)) = self.opened_repo() else { return };
        let shown = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.opened.as_mut() else { return };
            o.file = None;
            o.pages.forget(CHANGES_LIST);
            o.compare = against.map(|a| Compare { against: a, sides: (Load::Loading, Load::Loading) });
            o.version
        };
        self.watch.mark_dirty();
        let (Some(a), Some(b), Some(r)) = (against, shown, self.road(peers)) else { return };
        for (v, first) in [(a, true), (b, false)] {
            let (r2, id2, src, asked) = (r.clone(), id.clone(), r.records.clone(), repo.clone());
            act(async move { entity_sdk_repos::source::version(&src, &asked, &v).await }, move |read| {
                r2.set(&id2, |o| {
                    let Some(c) = o.compare.as_mut().filter(|c| c.against == a && o.version == Some(b)) else { return };
                    let side = if first { &mut c.sides.0 } else { &mut c.sides.1 };
                    *side = match read {
                        Ok(f) => Load::Ready(f),
                        Err(e) => Load::Failed(e.to_string()),
                    };
                })
            });
        }
    }

    /// A changed file while comparing: both sides' bytes, then their line diff.
    fn show_change(&mut self, peers: &Peers, rel: String) {
        let Some((id, repo)) = self.opened_repo() else { return };
        let sides = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.opened.as_mut() else { return };
            let Some(c) = &o.compare else { return };
            let content = |side: &Load<VersionFiles>| match side {
                Load::Ready(f) => match f.entries.get(&rel) {
                    Some(BundleEntry::File { content, .. }) => Some(*content),
                    _ => None,
                },
                _ => None,
            };
            // Each side is read at its own version (REPOS 13f.1): `against`, and the version shown.
            let at = |version: Option<Hash>, blob: Option<Hash>| Some(Side { version: version?, blob: blob? });
            let sides = (at(Some(c.against), content(&c.sides.0)), at(o.version, content(&c.sides.1)));
            o.file = Some((rel.clone(), Load::Loading));
            sides
        };
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        r.diff(&id, repo, rel, sides.0, sides.1);
    }

    fn show_file(&mut self, peers: &Peers, rel: String) {
        if self.state.borrow().opened.as_ref().is_some_and(|o| o.compare.is_some()) {
            return self.show_change(peers, rel);
        }
        let Some((id, repo)) = self.opened_repo() else { return };
        // An older version names its file's blob; the head's is read from its entry, there and then.
        let content = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.opened.as_mut() else { return };
            let content = match (&o.whole, &o.listed) {
                (Some(Load::Ready(f)), _) => match f.entries.get(&rel) {
                    Some(BundleEntry::File { content, .. }) => Some(Ok(*content)),
                    _ => return,
                },
                (Some(_), _) => return,
                // A published version: the entry its trie binds there, read now.
                (None, Some(Load::Ready(l))) => match l.bindings.get(&rel) {
                    Some(h) => Some(Err(*h)),
                    None => return,
                },
                (None, Some(_)) => return,
                (None, None) => None,
            };
            o.file = Some((rel.clone(), Load::Loading));
            (content, o.version)
        };
        let (content, version) = content;
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        match content {
            Some(Ok(c)) => r.older_bytes(&id, repo, rel, version, c),
            Some(Err(entry)) => r.listed_file(&id, repo, rel, version, entry),
            None => r.entry(&id, repo, rel),
        }
    }
}

/// How often the record of a build the host is walking is read again.
const BUILD_EVERY_MS: u32 = 2000;

/// The record's path while `b` is a build its host is still walking.
fn walking_at(b: &Building, host: &str) -> Option<String> {
    match b {
        Building::OnHost(s) if s.state == entity_sdk_builds_handler::State::Walking => Some(s.path(host)),
        _ => None,
    }
}

/// The host refused because the version holds no build file: `404` with exactly that error's words.
/// ⛔ Not *mentions the build file*: a missing input's words name it too (`.entity/build.toml: input
/// …`), and that build has a file — its input is what is missing (12-17 (p)).
fn no_build_file(e: &entity_sdk_dispatch::op_error::OpError) -> bool {
    matches!(e, entity_sdk_dispatch::op_error::OpError::Answered { status: 404, message: Some(m), .. }
        if *m == entity_sdk_repos::build::BuildError::NoBuildFile.to_string())
}

/// The host does not build for this device: `403` (its grant lacks what the build needs) or a `404`
/// that is not `app/builds`' own (no runner named, so no handler). ⛔ `app/builds` answers its own
/// `404 not_found` naming what is missing (a repository, an input); that is said as it is.
fn serves_no_builds(e: &entity_sdk_dispatch::op_error::OpError) -> bool {
    match e.status() {
        Some(403) => true,
        Some(404) => e.code() != Some("not_found"),
        _ => false,
    }
}

/// ⭐ **Follow a build its host walks**: read its record again every [`BUILD_EVERY_MS`] while the same
/// version shows the same build and the record says `walking`. A read that fails keeps what was shown
/// and stops; Refresh or Build again asks anew.
fn follow_build(r: Road, host: String, id: RepoId, version: Hash, at: String) {
    act(entity_sdk_dispatch::dispatch_handle::delay_ms(BUILD_EVERY_MS), move |()| {
        let shown = {
            let s = r.state.borrow();
            s.whose == r.whose
                && s.opened.as_ref().is_some_and(|o| {
                    o.version == Some(version) && o.build.as_ref().and_then(|b| walking_at(b, &host)).as_deref() == Some(at.as_str())
                })
        };
        if !shown {
            return;
        }
        let (d, on, asked) = (r.d.clone(), host.clone(), at.clone());
        act(async move { entity_sdk_builds_handler::read_started(&d, &on, &asked).await }, move |read| {
            let Ok(Some(record)) = read else { return };
            let building = Building::OnHost(Box::new(record));
            let again = walking_at(&building, &host).is_some();
            r.set(&id, |o| {
                if o.version == Some(version) {
                    o.build = Some(building);
                }
            });
            if again {
                follow_build(r, host, id, version, at);
            }
        });
    });
}

/// One publisher's repositories, as every read reaches them: the handle, the records over it, and
/// where the answers go. Cloned into each read; holds the state, never the window.
#[derive(Clone)]
struct Road {
    d: crate::adapters::entity::dispatch_handle::DispatchHandle,
    whose: String,
    records: Source,
    state: Rc<RefCell<State>>,
    dirty: crate::adapters::entity::window_watch::DirtyFlag,
}

impl Road {
    /// The publisher is read from its publication: a version is read whole, from the content route.
    fn published(&self) -> bool {
        self.records.is_published()
    }

    /// ⭐ **Then `next`, with the blob the head binds at `rel` when the publisher is another peer read
    /// live**: the one case where only the head's files are served (`unserved_live`). `None`: every
    /// version's bytes are readable here (a publication, or this peer's own store), and nothing is
    /// read. `Some(None)`: the head has no file at `rel`.
    fn after_head_blob(&self, repo: &Repo, rel: &str, next: impl FnOnce(&Road, Option<Option<Hash>>) + 'static) {
        if self.published() || self.whose == self.d.local_peer_id() {
            return next(self, None);
        }
        let (d, whose, r) = (self.d.clone(), self.whose.clone(), self.clone());
        let path = format!("{}{rel}", root_of(&whose, repo));
        act(
            async move { entity_sdk_dispatch::remote_read::read_entity_at(&d, &whose, &path).await },
            move |read| {
                let head = match read {
                    Ok(Some(e)) => match BundleEntry::from_entity(&e) {
                        Ok(BundleEntry::File { content, .. }) => Some(content),
                        _ => None,
                    },
                    _ => None,
                };
                next(&r, Some(head));
            },
        );
    }

    /// An older version's file: its bytes at that version (REPOS 13f.1).
    fn older_bytes(&self, id: &RepoId, repo: Repo, rel: String, version: Option<Hash>, content: Hash) {
        let (src, r, id, asked, again) = (self.records.clone(), self.clone(), id.clone(), rel.clone(), repo.clone());
        act(
            async move { entity_sdk_repos::source::file_bytes(&src, &repo, &asked, version.as_ref(), &content).await },
            move |read| match read {
                Ok(b) => r.shown(&id, &rel, Ok(Shown::of(b))),
                Err(e) => r.not_served(&id, again, rel, None, Some(content), e.to_string()),
            },
        );
    }

    /// A change's two sides, each read at its version and compared (`source::file_diff`).
    fn diff(&self, id: &RepoId, repo: Repo, rel: String, from: Option<Side>, to: Option<Side>) {
        let (src, r, id, asked, again) = (self.records.clone(), self.clone(), id.clone(), rel.clone(), repo.clone());
        act(
            async move { entity_sdk_repos::source::file_diff(&src, &repo, &asked, from, to).await },
            move |read| {
                use entity_sdk_repos::source::FileDiff;
                match read {
                    Ok(d) => r.shown(
                        &id,
                        &rel,
                        Ok(match d {
                            FileDiff::Text(t) => Shown::Text(t),
                            FileDiff::Binary(n) => Shown::Binary(n),
                            FileDiff::TooDifferent => Shown::TooDifferent,
                        }),
                    ),
                    Err(e) => r.not_served(&id, again, rel, from.map(|s| s.blob), to.map(|s| s.blob), e.to_string()),
                }
            },
        );
    }

    /// ⭐ **A read refused by another peer read live**: when a side is one its head does not bind, that
    /// peer serves only its head (no Am. 9, or bytes it never admitted, 13f.2) — say so, with the file
    /// as it is now where that is the newer side. Anything else is the read's own error.
    fn not_served(&self, id: &RepoId, repo: Repo, rel: String, from: Option<Hash>, to: Option<Hash>, why: String) {
        let id = id.clone();
        self.after_head_blob(&repo.clone(), &rel.clone(), move |r, head| match head {
            Some(head) if unserved_live(from, head) || unserved_live(to, head) => match to.filter(|t| Some(*t) == head) {
                Some(now) => r.current_only(&id, repo, rel, now),
                None => r.shown(&id, &rel, Ok(Shown::OlderNotServed(None))),
            },
            _ => r.shown(&id, &rel, Err(why)),
        });
    }

    /// A change whose older side is not served live: the note, and the file as it is now.
    fn current_only(&self, id: &RepoId, repo: Repo, rel: String, now: Hash) {
        let (src, r, id, asked) = (self.records.clone(), self.clone(), id.clone(), rel.clone());
        act(
            async move { entity_sdk_repos::source::file_bytes(&src, &repo, &asked, None, &now).await },
            move |read| {
                let shown = read.map_err(|e| e.to_string()).map(|b| {
                    Shown::OlderNotServed(match Shown::of(b) {
                        Shown::Text(t) => Some(t),
                        _ => None,
                    })
                });
                r.shown(&id, &rel, shown)
            },
        );
    }

    /// Change the open repository, if it is still `id` and still this publisher's, and redraw.
    fn set(&self, id: &RepoId, f: impl FnOnce(&mut Opened)) {
        if self.state.borrow().whose == self.whose {
            set_opened(&self.state, id, f);
        }
        self.dirty.mark();
    }

    /// ⭐ Whether `keeper` keeps this publisher's `repo`: its declaration, naming the repository's `{H}`,
    /// read on it (`B-408`; keep §9.1).
    fn read_kept(&self, id: &RepoId, repo: &Repo, keeper: String) {
        self.set(id, |o| o.kept = Some(Keeping::Reading { keeper: keeper.clone() }));
        let at = entity_sdk_repos::kept::declaration_path(&keeper, &self.whose, repo);
        let (d, r, id, on) = (self.d.clone(), self.clone(), id.clone(), keeper.clone());
        act(async move { entity_sdk_dispatch::remote_read::read_entity_at(&d, &on, &at).await }, move |read| {
            r.set(&id, |o| {
                o.kept = Some(match read {
                    Ok(Some(_)) => Keeping::Kept { keeper },
                    Ok(None) => Keeping::NotKept { keeper },
                    Err(e) => Keeping::Failed { keeper, why: e.to_string() },
                })
            });
        });
    }

    fn log(&self, id: &RepoId) {
        let (records, whose, asked, r, id) = (self.records.clone(), self.whose.clone(), id.clone(), self.clone(), id.clone());
        act(async move { entity_sdk_repos::read::log(&records, &whose, &asked, None).await }, move |read| {
            r.set(&id, |o| {
                o.log = match read {
                    Ok(l) => Load::Ready(l),
                    Err(e) => Load::Failed(e.to_string()),
                }
            })
        });
    }

    /// The default branch's version (§3.2), then its top folder.
    fn head(&self, id: &RepoId, repo: Repo) {
        let (records, whose, asked, r, id) = (self.records.clone(), self.whose.clone(), repo.clone(), self.clone(), id.clone());
        act(async move { entity_sdk_repos::read::head(&records, &whose, &asked).await }, move |read| {
            let head = read.ok().flatten();
            let published = r.published();
            r.set(&id, |o| {
                o.head = head;
                o.version = head;
            });
            match head {
                Some(v) if published => r.listing(&id, repo, v),
                Some(_) => r.list(&id, &repo, String::new()),
                None => {}
            }
        });
    }

    /// A head file's entry, read where the tree binds it: then its bytes, or what it is instead.
    fn entry(&self, id: &RepoId, repo: Repo, rel: String) {
        let (d, whose, r, id) = (self.d.clone(), self.whose.clone(), self.clone(), id.clone());
        let path = format!("{}{rel}", root_of(&whose, &repo));
        act(
            async move { entity_sdk_dispatch::remote_read::read_entity_at(&d, &whose, &path).await },
            move |read| {
                let entry = match read {
                    Ok(Some(e)) => BundleEntry::from_entity(&e).map_err(|why| why.to_string()),
                    Ok(None) => Err(String::new()),
                    Err(e) => Err(e.to_string()),
                };
                match entry {
                    Ok(BundleEntry::File { content, .. }) => r.head_bytes(&id, repo, rel, content),
                    Ok(BundleEntry::Link { target }) => {
                        r.shown(&id, &rel, Ok(Shown::Link(String::from_utf8_lossy(&target).into_owned())))
                    }
                    // An empty folder is listed as a name with nothing under it: open it.
                    Ok(BundleEntry::Directory) => r.set(&id, |o| {
                        if matches!(&o.file, Some((shown, _)) if *shown == rel) {
                            o.file = None;
                            o.expanded.insert(format!("{rel}/"));
                            o.folders.insert(format!("{rel}/"), Load::Ready(Vec::new()));
                        }
                    }),
                    Err(why) => r.shown(&id, &rel, Err(why)),
                }
            },
        );
    }

    /// A head file's bytes: through the file live (`live::file_bytes`), or the blob and its chunks from
    /// the publication's content route, each checked against its hash.
    fn head_bytes(&self, id: &RepoId, repo: Repo, rel: String, content: Hash) {
        let (src, r, id, asked) = (self.records.clone(), self.clone(), id.clone(), rel.clone());
        act(
            async move { entity_sdk_repos::source::file_bytes(&src, &repo, &asked, None, &content).await },
            move |read| r.shown(&id, &rel, read.map(Shown::of).map_err(|e| e.to_string())),
        );
    }

    /// The open file is `rel`'s answer, if `rel` is still the one open.
    fn shown(&self, id: &RepoId, rel: &str, read: Result<Shown, String>) {
        self.set(id, |o| {
            if matches!(&o.file, Some((shown, _)) if shown == rel) {
                o.file = Some((
                    rel.to_string(),
                    match read {
                        Ok(s) => Load::Ready(s),
                        Err(e) => Load::Failed(e),
                    },
                ));
            }
        })
    }

    /// ⭐ One folder of the head: one listing, nothing below it read. The top's opens the README.
    fn list(&self, id: &RepoId, repo: &Repo, folder: String) {
        set_opened(&self.state, id, |o| {
            o.folders.insert(folder.clone(), Load::Loading);
        });
        let (d, whose, r, id, repo) = (self.d.clone(), self.whose.clone(), self.clone(), id.clone(), repo.clone());
        let at = format!("{}{folder}", root_of(&whose, &repo));
        act(
            async move { entity_sdk_dispatch::remote_read::list_children_at(&d, &whose, &at).await },
            move |read| {
                let mut readme = None;
                r.set(&id, |o| {
                    if o.whole.is_none() && o.listed.is_none() && o.folders.contains_key(&folder) {
                        let listing = match read {
                            Ok(l) => Load::Ready(children_of_listing(l)),
                            Err(e) => Load::Failed(e.to_string()),
                        };
                        readme = open_readme(o, &folder, &listing);
                        o.folders.insert(folder.clone(), listing);
                    }
                });
                if let Some(rel) = readme {
                    r.entry(&id, repo, rel);
                }
            },
        );
    }

    /// An older version, fetched whole (no tree binds it); its top folder drawn, its README opened.
    /// ⭐ **A published version's paths, from its trie alone** (`B-450`): the top folder is cut from
    /// them at once, and its README opened as a whole version's is.
    fn listing(&self, id: &RepoId, repo: Repo, v: Hash) {
        let Source::Published(p) = self.records.clone() else { return };
        set_opened(&self.state, id, |o| {
            o.listed = Some(Load::Loading);
            o.folders.insert(String::new(), Load::Loading);
        });
        let (r, id) = (self.clone(), id.clone());
        act(async move { entity_sdk_repos::bundle::version_bindings_in(&p.content(), &v).await }, move |read| {
            let mut readme = None;
            r.set(&id, |o| {
                if o.version != Some(v) {
                    return;
                }
                match read {
                    Ok(l) => {
                        let top = Load::Ready(children_of(&l.bindings, ""));
                        if let Some(rel) = open_readme(o, "", &top) {
                            readme = l.bindings.get(&rel).map(|h| (rel, *h));
                        }
                        o.folders.insert(String::new(), top);
                        o.listed = Some(Load::Ready(l));
                    }
                    Err(e) => {
                        o.folders.insert(String::new(), Load::Failed(e.to_string()));
                        o.listed = Some(Load::Failed(e.to_string()));
                    }
                }
            });
            if let Some((rel, entry)) = readme {
                r.listed_file(&id, repo, rel, Some(v), entry);
            }
        });
    }

    /// A published version's file: the entry its trie binds under `entry`, then the file's bytes, or
    /// what it is instead (a link is named, never followed).
    fn listed_file(&self, id: &RepoId, repo: Repo, rel: String, version: Option<Hash>, entry: Hash) {
        let Source::Published(p) = self.records.clone() else { return };
        let (r, id, asked) = (self.clone(), id.clone(), rel.clone());
        act(async move { entity_sdk_repos::bundle::entry_in(&p.content(), &entry, &asked).await }, move |read| match read {
            Ok(BundleEntry::File { content, .. }) => r.older_bytes(&id, repo, rel, version, content),
            Ok(BundleEntry::Link { target }) => r.shown(&id, &rel, Ok(Shown::Link(String::from_utf8_lossy(&target).into_owned()))),
            // An empty folder is listed as a name with nothing under it: open it, as the live road does.
            Ok(BundleEntry::Directory) => r.set(&id, |o| {
                if matches!(&o.file, Some((shown, _)) if *shown == rel) {
                    o.file = None;
                    o.expanded.insert(format!("{rel}/"));
                    o.folders.insert(format!("{rel}/"), Load::Ready(Vec::new()));
                }
            }),
            Err(e) => r.shown(&id, &rel, Err(e.to_string())),
        });
    }

    fn whole(&self, id: &RepoId, repo: Repo, v: Hash) {
        set_opened(&self.state, id, |o| {
            o.folders.insert(String::new(), Load::Loading);
        });
        let (r, id, src, asked) = (self.clone(), id.clone(), self.records.clone(), repo.clone());
        act(async move { entity_sdk_repos::source::version(&src, &asked, &v).await }, move |read| {
            let mut readme = None;
            r.set(&id, |o| {
                if o.version != Some(v) {
                    return;
                }
                match read {
                    Ok(f) => {
                        let top = Load::Ready(children_of(&f.entries, ""));
                        if let Some(rel) = open_readme(o, "", &top) {
                            if let Some(BundleEntry::File { content, .. }) = f.entries.get(&rel) {
                                readme = Some((rel, *content));
                            }
                        }
                        o.folders.insert(String::new(), top);
                        o.whole = Some(Load::Ready(f));
                    }
                    Err(e) => {
                        o.folders.insert(String::new(), Load::Failed(e.to_string()));
                        o.whole = Some(Load::Failed(e.to_string()));
                    }
                }
            });
            if let Some((rel, content)) = readme {
                r.head_bytes(&id, repo, rel, content);
            }
        });
    }
}

/// ⭐ **The README, opened with the repository** so the pane beside the tree is never empty on open:
/// when `folder` is the top, nothing is open yet and `listing` names a README, mark it open and
/// answer its path, which the caller then reads.
fn open_readme(o: &mut Opened, folder: &str, listing: &Load<Vec<Child>>) -> Option<String> {
    if !folder.is_empty() || o.file.is_some() {
        return None;
    }
    let Load::Ready(children) = listing else { return None };
    let rel = readme_of(children)?;
    o.file = Some((rel.clone(), Load::Loading));
    Some(rel)
}

/// The README among a folder's children: `README.md` before any other `README*`, case aside.
pub fn readme_of(children: &[Child]) -> Option<String> {
    let files = || children.iter().filter(|c| !c.folder);
    files()
        .find(|c| c.name.eq_ignore_ascii_case("readme.md"))
        .or_else(|| files().find(|c| c.name.to_ascii_lowercase().starts_with("readme")))
        .map(|c| c.name.clone())
}

/// Change the open repository, if it is still `id`.
fn set_opened(state: &Rc<RefCell<State>>, id: &RepoId, f: impl FnOnce(&mut Opened)) {
    if let Some(o) = state.borrow_mut().opened.as_mut().filter(|o| o.id == *id) {
        f(o);
    }
}

/// A version hash from the hex the renderer wrote.
fn hash_of(hex: &str) -> Option<Hash> {
    if !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect();
    Hash::from_bytes(&bytes?).ok()
}

/// How many times a live catalog is read again while it settles, [`SETTLE_EVERY_MS`] apart: B versions
/// the folders it was started with one after another, seconds after it starts. A window opened first
/// said *"No repositories here yet"* until Refresh, a Refresh its list did not even offer, and once one
/// had appeared it showed that one alone (12-16 (j), a fresh B: the two arrived 30 s and 41 s after
/// boot, and a 30 s bound missed the second). A bound, not a signal: B's doorbell is gap 7
/// (`DESIGN-2026-12-16-i`), and Refresh is on every screen of the window.
pub const SETTLE_REREADS: u32 = 20;
pub const SETTLE_EVERY_MS: u32 = 3000;

/// How many repositories the window shows for `whose`, while it shows that peer's list.
fn listed(s: &State, whose: &str) -> Option<usize> {
    if s.whose != whose || s.opened.is_some() {
        return None;
    }
    match &s.catalog {
        Load::Ready(None) => Some(0),
        Load::Ready(Some(rows)) => Some(rows.len()),
        _ => None,
    }
}

/// ⭐ **After the live catalog of `whose` is read, read it again `left` more times** while the window
/// still shows that peer's list, the answer replacing the list in place. Not until it *agrees*: B's
/// folders arrive 12 s apart, and four reads 3 s apart agreed on the first alone.
fn reread_while_settling(
    d: crate::adapters::entity::dispatch_handle::DispatchHandle,
    whose: String,
    state: std::rc::Weak<RefCell<State>>,
    dirty: crate::adapters::entity::window_watch::DirtyFlag,
    left: u32,
) {
    match state.upgrade() {
        Some(rc) if left > 0 && listed(&rc.borrow(), &whose).is_some() => {}
        _ => return,
    }
    act(entity_sdk_dispatch::dispatch_handle::delay_ms(SETTLE_EVERY_MS), move |()| {
        let Some(rc) = state.upgrade() else { return };
        if listed(&rc.borrow(), &whose).is_none() {
            return;
        }
        let src = Source::Live(entity_sdk_repos::live::source(&d, &whose));
        act(
            async move { entity_sdk_repos::read::catalog(&src).await },
            move |read| {
                let Some(rc) = state.upgrade() else { return };
                {
                    let mut s = rc.borrow_mut();
                    if listed(&s, &whose).is_none() {
                        return;
                    }
                    if let Ok(c) = read {
                        s.catalog = Load::Ready(c.map(|(_, rows)| rows));
                    }
                }
                dirty.mark();
                reread_while_settling(d, whose, state, dirty, left - 1);
            },
        );
    });
}

impl WindowView for ReposWindow {
    fn title(&self) -> String {
        crate::i18n::window_title(TYPE_NAME)
    }

    fn type_name(&self) -> &'static str {
        TYPE_NAME
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// ⭐ **A changed grant on the peer shown reads it again** (AUDIT-2026-12-17-a), from this page's
    /// own tree: one subscribed read a frame.
    fn tick(&mut self, peers: &Peers) {
        let whose = self.state.borrow().whose.clone();
        if whose == self.peer_id {
            // ⭐ Opened on this device and it lists none (`B-450`): show the first peer that lists some.
            if !self.picked && self.state.borrow().counts.get(&self.peer_id) == Some(&Load::Ready(0)) {
                let to = better_start(
                    publishers(peers, &self.peer_id),
                    &self.state.borrow().counts,
                    served_here(peers, &self.peer_id).as_deref(),
                    &self.peer_id,
                );
                if let Some(to) = to {
                    self.picked = true;
                    self.pick(peers, &to);
                }
            }
            return;
        }
        let held = crate::adapters::connectivity::grant_follower::held_token(peers, &self.peer_id, &whose);
        if held != self.seen_grant {
            self.seen_grant = held;
            self.load_catalog(peers);
        }
    }

    /// ⭐ **Aimed at a publisher's repositories** (`entity+ref://{peer}/app/repos/…`, the viewer row
    /// `open_target` routes here, workflow C5): that publisher, read live when this peer reaches it
    /// and from its publication otherwise; a payload naming a repository opens it.
    fn aim(&mut self, target: &crate::base::entity_ref::EntityRef, peers: &Peers) -> crate::shell::windowing::window::Aim {
        use crate::shell::windowing::window::Aim;
        let Some(payload) = crate::domain::open_target::payload(target, crate::domain::open_target::REPOS_SEGMENT) else {
            return Aim::NotMine;
        };
        if target.peer().is_empty() {
            return Aim::Unusable("names no publisher, and a catalog is somebody's"); // i18n-ignore — a D13 field
        }
        self.picked = true;
        self.pick(peers, target.peer());
        let first = payload.trim_start_matches('/').split('/').next().unwrap_or_default();
        if let Ok(id) = RepoId::parse(first) {
            self.open(peers, id);
        }
        Aim::Aimed
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { window_id, event, value } = action else {
            return;
        };
        if *window_id != self.window_id {
            return;
        }
        match event.as_str() {
            WHOSE_EVENT => {
                self.picked = true;
                self.pick(peers, value);
            }
            OPEN_EVENT if value.is_empty() => {
                self.state.borrow_mut().opened = None;
                self.watch.mark_dirty();
            }
            OPEN_EVENT => {
                if let Ok(id) = RepoId::new(value) {
                    self.open(peers, id);
                }
            }
            VERSION_EVENT => {
                if let Some(v) = hash_of(value) {
                    self.show_version(peers, v);
                }
            }
            FOLDER_EVENT => self.toggle_folder(peers, value.clone()),
            FILE_EVENT => self.show_file(peers, value.clone()),
            COMPARE_EVENT => self.compare(peers, hash_of(value)),
            WRAP_EVENT => {
                let wrap = value == "on";
                let _ = peers.rewrite_act(&self.peer_id, viewer_state_path(&self.peer_id), move |_| {
                    code_view_entity(wrap).map_err(|e| tracing::warn!(error = %e, "repos: the wrap setting would not encode")).ok()
                });
                self.watch.mark_dirty();
            }
            BUILD_EVENT => self.build(peers),
            KEEP_EVENT => self.keep(peers),
            MORE_EVENT => {
                if let Some(o) = self.state.borrow_mut().opened.as_mut() {
                    o.pages.more(value);
                }
                self.watch.mark_dirty();
            }
            REFRESH_EVENT => {
                let opened = self.state.borrow().opened.as_ref().map(|o| o.id.clone());
                self.load_catalog(peers);
                self.count_all(peers);
                if let Some(id) = opened {
                    self.open(peers, id);
                }
            }
            _ => {}
        }
    }

    /// The viewer is a kept element the renderer moves into each frame; every other element is drawn
    /// from the state, and no closure captures an element.
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        let state = self.state.borrow();
        let whose = ordered(publishers(peers, &self.peer_id), &state.counts, served_here(peers, &self.peer_id).as_deref());
        let name = |pid: &str| crate::shell::views::display_name(peers, pid);
        crate::shell::dom::repos::render(container, ctx, &state, &whose, &name, &self.view, wraps(peers, &self.peer_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔ The operator's compare, 12-15 (d): `+` read, every `~` and `-` was refused by the live peer.
    #[test]
    fn a_peer_read_live_serves_only_the_side_its_head_binds() {
        let (old, new) = (Hash::compute("t", b"old"), Hash::compute("t", b"new"));
        // `+`: no older side, the newer is the head's.
        assert!(!unserved_live(None, Some(new)) && !unserved_live(Some(new), Some(new)));
        // `~` against the head: the older side is not served, the current one is.
        assert!(unserved_live(Some(old), Some(new)));
        // `-`: the head has no file there, so the only side is not served.
        assert!(unserved_live(Some(old), None) && !unserved_live(None, None));
        // Unchanged since: the older version's blob is the head's, so it is served.
        assert!(!unserved_live(Some(old), Some(old)));
    }

    /// 12-17 (p): a missing input named the build file in its words, and was said as *no build file*;
    /// a missing repository was said as *does not build for this device*.
    #[test]
    fn a_build_refusal_is_said_as_what_it_is() {
        use entity_sdk_dispatch::op_error::OpError;
        use entity_sdk_repos::build::BuildError;
        let answered = |status, code: &str, m: String| OpError::Answered { status, code: Some(code.into()), message: Some(m) };
        let none = answered(404, "not_found", BuildError::NoBuildFile.to_string());
        let input = answered(404, "not_found", BuildError::Input("core".into(), "no repository `core` here".into()).to_string());
        let repo = answered(404, "not_found", "there is no repository `demo` here".into());
        let no_handler = answered(404, "handler_not_found", "app/builds".into());
        let grant = answered(403, "capability_denied", "you may not run builds here (step `app`)".into());
        assert!(no_build_file(&none) && !serves_no_builds(&none));
        assert!(!no_build_file(&input) && !serves_no_builds(&input), "{input}");
        assert!(!no_build_file(&repo) && !serves_no_builds(&repo));
        assert!(serves_no_builds(&no_handler) && serves_no_builds(&grant));
    }

    #[test]
    fn a_file_is_text_only_when_it_reads_as_text() {
        assert_eq!(Shown::of(b"fn main() {}\n".to_vec()), Shown::Text("fn main() {}\n".into()));
        assert_eq!(Shown::of(vec![0x89, b'P', b'N', b'G', 0, 1]), Shown::Binary(6));
        assert_eq!(Shown::of(vec![0xff, 0xfe, b'a']), Shown::Binary(3));
        assert_eq!(Shown::of(vec![b'a'; VIEW_LIMIT + 1]), Shown::TooLarge(VIEW_LIMIT + 1));
    }

    /// ⭐ `B-450` (the operator, 12-22: *"I have to click through every peer"*): the peer this origin
    /// serves leads, then every peer that lists repositories, then the unread and the refused, and the
    /// ones that list none last; a refusal is never sorted as none.
    #[test]
    fn the_picker_leads_with_the_peer_served_here_then_whoever_lists_repositories() {
        let whose = vec![
            ("me".to_string(), Whose::ThisDevice),
            ("A".into(), Whose::Published),
            ("B".into(), Whose::Published),
            ("HERE".into(), Whose::Published),
            ("C".into(), Whose::Connected),
            ("D".into(), Whose::Published),
        ];
        let counts: BTreeMap<String, Load<usize>> = [
            ("me".to_string(), Load::Ready(0)),
            ("A".into(), Load::Ready(0)),
            ("B".into(), Load::Failed("refused".into())),
            ("HERE".into(), Load::Loading),
            ("C".into(), Load::Ready(2)),
        ]
        .into_iter()
        .collect();
        let order: Vec<String> = ordered(whose.clone(), &counts, Some("HERE")).into_iter().map(|(p, _)| p).collect();
        assert_eq!(order, ["HERE", "C", "B", "D", "me", "A"]);
        // The peer served here, read and found empty, goes with the empty ones.
        let mut empty_here = counts.clone();
        empty_here.insert("HERE".into(), Load::Ready(0));
        let order: Vec<String> = ordered(whose, &empty_here, Some("HERE")).into_iter().map(|(p, _)| p).collect();
        assert_eq!(order, ["C", "B", "D", "me", "A", "HERE"]);
    }

    /// ⭐ `B-450`: a window that opened on this device, which lists none, moves to the first peer that
    /// lists some — the peer served here first — and stays while this device is unread or lists some.
    #[test]
    fn a_window_on_an_empty_device_moves_to_the_first_peer_with_repositories() {
        let whose = vec![
            ("me".to_string(), Whose::ThisDevice),
            ("C".into(), Whose::Connected),
            ("HERE".into(), Whose::Published),
        ];
        let mut counts: BTreeMap<String, Load<usize>> =
            [("me".to_string(), Load::Ready(0)), ("C".into(), Load::Ready(1)), ("HERE".into(), Load::Ready(6))].into_iter().collect();
        assert_eq!(better_start(whose.clone(), &counts, Some("HERE"), "me").as_deref(), Some("HERE"));
        assert_eq!(better_start(whose.clone(), &counts, None, "me").as_deref(), Some("C"));
        counts.insert("me".into(), Load::Loading);
        assert_eq!(better_start(whose.clone(), &counts, Some("HERE"), "me"), None, "this device not read yet: stay");
        counts.insert("me".into(), Load::Ready(3));
        assert_eq!(better_start(whose.clone(), &counts, Some("HERE"), "me"), None, "this device lists some: stay");
        let none: BTreeMap<String, Load<usize>> = [("me".to_string(), Load::Ready(0)), ("C".into(), Load::Failed("x".into()))].into_iter().collect();
        assert_eq!(better_start(whose, &none, Some("HERE"), "me"), None, "nobody known to list any: stay");
    }

    /// A catalog that is not there is none; a refusal is not a count.
    #[test]
    fn a_missing_catalog_counts_none_and_a_refusal_counts_nothing() {
        assert_eq!(count_of::<(), String>(Ok(None)), Load::Ready(0));
        assert_eq!(count_of::<(), String>(Ok(Some(((), Vec::new())))), Load::Ready(0));
        assert_eq!(count_of::<(), String>(Err("403".into())), Load::Failed("403".into()));
    }

    #[test]
    fn this_device_is_always_the_first_publisher() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        assert_eq!(publishers(&peers, &sys).first(), Some(&(sys.clone(), Whose::ThisDevice)));
    }

    #[test]
    fn the_wrap_setting_round_trips_and_its_absence_is_no_wrap() {
        assert!(wrap_of(&code_view_entity(true).unwrap()));
        assert!(!wrap_of(&code_view_entity(false).unwrap()));
        let other = entity_entity::Entity::new("app/entity-browser/open-with", code_view_entity(true).unwrap().data).unwrap();
        assert!(!wrap_of(&other), "another record's bytes are not this setting");
        assert!(viewer_state_path("p1").starts_with("/p1/"));
    }

    #[test]
    fn a_version_round_trips_through_the_hex_the_renderer_writes() {
        let h = Hash::sha256_over_bytes(b"v");
        assert_eq!(hash_of(&h.to_hex()), Some(h));
        assert_eq!(hash_of("zz"), None);
    }

    /// ⭐ One folder of a version held whole: only its own children, each once, folders first — the
    /// 6,651-row table this replaced drew every path at once.
    #[test]
    fn a_folder_lists_only_its_own_children_folders_first() {
        let entries: BTreeMap<String, ()> = ["Cargo.toml", "src", "src/lib.rs", "src/a/b.rs", "src/a/c.rs", "README.md", "docs/x.md"]
            .iter()
            .map(|p| (p.to_string(), ()))
            .collect();
        let top = children_of(&entries, "");
        let names: Vec<(&str, bool)> = top.iter().map(|c| (c.name.as_str(), c.folder)).collect();
        assert_eq!(names, vec![("docs", true), ("src", true), ("Cargo.toml", false), ("README.md", false)]);
        let src = children_of(&entries, "src/");
        let names: Vec<(&str, bool)> = src.iter().map(|c| (c.name.as_str(), c.folder)).collect();
        assert_eq!(names, vec![("a", true), ("lib.rs", false)]);
        assert!(children_of(&entries, "nope/").is_empty());
    }

    #[test]
    fn a_listed_name_with_something_under_it_is_a_folder() {
        use entity_sdk_dispatch::remote_read::ListingChild;
        let got = children_of_listing(vec![
            ListingChild { name: "z.rs".into(), bound: true, has_children: false },
            ListingChild { name: "src".into(), bound: true, has_children: true },
        ]);
        assert_eq!(got, vec![Child { name: "src".into(), folder: true }, Child { name: "z.rs".into(), folder: false }]);
    }

    #[test]
    fn the_readme_is_the_markdown_one_first_and_never_a_folder() {
        let c = |name: &str, folder: bool| Child { name: name.into(), folder };
        assert_eq!(readme_of(&[c("README", true), c("readme.txt", false), c("ReadMe.md", false)]), Some("ReadMe.md".into()));
        assert_eq!(readme_of(&[c("README.rst", false), c("src", true)]), Some("README.rst".into()));
        assert_eq!(readme_of(&[c("README", true), c("lib.rs", false)]), None);
    }

    /// `B-381`: Build is offered where the version shown may hold `.entity/build.toml`, and not
    /// before its top folder is read. Falsify: offer it always ⇒ the second assert fails.
    #[test]
    fn build_is_offered_only_where_the_top_folder_names_entity() {
        let mut o = Opened {
            id: RepoId::new("demo").unwrap(),
            repo: Load::Loading,
            head: None,
            log: Load::Loading,
            version: None,
            whole: None,
            listed: None,
            folders: BTreeMap::new(),
            expanded: BTreeSet::new(),
            pages: Default::default(),
            file: None,
            compare: None,
            build: None,
            kept: None,
        };
        assert!(!o.may_build(), "nothing read yet");
        let top = |names: &[(&str, bool)]| {
            Load::Ready(names.iter().map(|(n, f)| Child { name: n.to_string(), folder: *f }).collect())
        };
        o.folders.insert(String::new(), top(&[("src", true), ("README.md", false)]));
        assert!(!o.may_build());
        o.folders.insert(String::new(), top(&[(".entity", true), ("src", true)]));
        assert!(o.may_build());
        o.folders.insert(String::new(), top(&[(".entity", false)]));
        assert!(!o.may_build(), "a file called .entity is not the folder");
    }

    #[test]
    fn window_type_is_system_scoped() {
        let t = ReposWindow::window_type();
        assert_eq!(t.name, TYPE_NAME);
        assert!(matches!(t.scope, crate::shell::windowing::window::WindowScope::System));
    }
}
