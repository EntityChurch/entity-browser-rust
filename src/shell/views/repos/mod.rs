//! **Repositories** — browse a peer's repositories (`B-374`, `APP-CONVENTION-REPOS`): its catalog, a
//! repository's versions with who made each, its files a folder at a time, and a file, coloured by
//! its language. Mostly a reader, as the operator framed it (12-13 (c)).
//!
//! ⭐ **Any peer, live, the way a feed or a site is read**: this device, the native peer, or any peer
//! this one is connected to. Every read is a typed op in an `entity-sdk-*` crate, the SAME the `repo`
//! verb calls (`read` for the catalog, head and log; `live::file_bytes` for a file, through the file).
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
/// Read everything shown again (another peer's repository changes with no signal here).
pub const REFRESH_EVENT: &str = "repos_refresh";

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
    /// A link (§2.2): never followed.
    Link(String),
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
    /// An older version's files, fetched whole: no tree binds them. `None` on the head.
    pub whole: Option<Load<VersionFiles>>,
    /// ⭐ **Each folder read so far**, keyed `""` (the top) or ending in `/`, folders first. A folder
    /// is read when it is first opened and kept while the version is shown.
    pub folders: BTreeMap<String, Load<Vec<Child>>>,
    /// The folders open in the tree. The top is always open.
    pub expanded: BTreeSet<String>,
    /// The file open beside the tree.
    pub file: Option<(String, Load<Shown>)>,
}

/// What the window shows. One peer's repositories at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub whose: String,
    pub catalog: Load<Option<Vec<CatalogRow>>>,
    pub opened: Option<Opened>,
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
    out
}

/// How a publisher is named in the picker (S6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    ThisDevice,
    NativePeer,
    Connected,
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
                        catalog: Load::Loading,
                        opened: None,
                    })),
                    #[cfg(target_arch = "wasm32")]
                    view: Rc::new(RefCell::new(None)),
                };
                // This device's repositories change by its own writes; the native peers it manages
                // come and go by their ledger. Another peer's repositories change with no signal
                // here: Refresh reads them again.
                pm.watch_prefix(&mut window.watch, &sys, format!("/{sys}/app/repos/"));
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
                window.load_catalog(pm);
                Box::new(window)
            },
        }
    }

    /// The road every read takes: the system peer's handle, and the publisher's records over it.
    fn road(&self, peers: &Peers) -> Option<Road> {
        let d = peers.dispatch_handle(&self.peer_id)?;
        let whose = self.state.borrow().whose.clone();
        Some(Road { records: entity_sdk_repos::live::source(&d, &whose), d, whose, state: self.state.clone(), dirty: self.watch.flag() })
    }

    fn load_catalog(&mut self, peers: &Peers) {
        self.state.borrow_mut().catalog = Load::Loading;
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        let (state, dirty, whose) = (r.state.clone(), r.dirty.clone(), r.whose.clone());
        let records = r.records;
        act(async move { entity_sdk_repos::read::catalog(&records).await }, move |read| {
            let mut s = state.borrow_mut();
            if s.whose == whose {
                s.catalog = match read {
                    Ok(c) => Load::Ready(c.map(|(_, rows)| rows)),
                    Err(e) => Load::Failed(e.to_string()),
                };
            }
            dirty.mark();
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
            folders: BTreeMap::new(),
            expanded: BTreeSet::new(),
            file: None,
        });
        self.watch.mark_dirty();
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
            r.head(&id, repo);
        });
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
            o.folders.clear();
            o.expanded.clear();
            o.whole = if o.head == Some(v) { None } else { Some(Load::Loading) };
            o.head == Some(v)
        };
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        if head {
            r.list(&id, &repo, String::new());
        } else {
            r.whole(&id, repo, v);
        }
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
            } else {
                o.whole.is_none()
            }
        };
        self.watch.mark_dirty();
        if read {
            if let Some(r) = self.road(peers) {
                r.list(&id, &repo, folder);
            }
        }
    }

    fn show_file(&mut self, peers: &Peers, rel: String) {
        let Some((id, repo)) = self.opened_repo() else { return };
        // An older version names its file's blob; the head's is read from its entry, there and then.
        let content = {
            let mut s = self.state.borrow_mut();
            let Some(o) = s.opened.as_mut() else { return };
            let content = match &o.whole {
                Some(Load::Ready(f)) => match f.entries.get(&rel) {
                    Some(BundleEntry::File { content, .. }) => Some(*content),
                    _ => return,
                },
                Some(_) => return,
                None => None,
            };
            o.file = Some((rel.clone(), Load::Loading));
            content
        };
        self.watch.mark_dirty();
        let Some(r) = self.road(peers) else { return };
        match content {
            Some(c) => r.bytes(&id, repo, rel, c),
            None => r.entry(&id, repo, rel),
        }
    }
}

/// One publisher's repositories, as every read reaches them: the handle, the records over it, and
/// where the answers go. Cloned into each read; holds the state, never the window.
#[derive(Clone)]
struct Road {
    d: crate::adapters::entity::dispatch_handle::DispatchHandle,
    whose: String,
    records: entity_sdk_repos::live::Live,
    state: Rc<RefCell<State>>,
    dirty: crate::adapters::entity::window_watch::DirtyFlag,
}

impl Road {
    /// Change the open repository, if it is still `id` and still this publisher's, and redraw.
    fn set(&self, id: &RepoId, f: impl FnOnce(&mut Opened)) {
        if self.state.borrow().whose == self.whose {
            set_opened(&self.state, id, f);
        }
        self.dirty.mark();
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
            r.set(&id, |o| {
                o.head = head;
                o.version = head;
                o.whole = None;
            });
            if head.is_some() {
                r.list(&id, &repo, String::new());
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
                    Ok(BundleEntry::File { content, .. }) => r.bytes(&id, repo, rel, content),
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

    /// A file's bytes, through the file (`live::file_bytes`).
    fn bytes(&self, id: &RepoId, repo: Repo, rel: String, content: Hash) {
        let (d, whose, r, id, asked) = (self.d.clone(), self.whose.clone(), self.clone(), id.clone(), rel.clone());
        act(
            async move { entity_sdk_repos::live::file_bytes(&d, &whose, &repo, &asked, &content).await },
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
                    if o.whole.is_none() && o.folders.contains_key(&folder) {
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
    fn whole(&self, id: &RepoId, repo: Repo, v: Hash) {
        set_opened(&self.state, id, |o| {
            o.folders.insert(String::new(), Load::Loading);
        });
        let (d, whose, r, id, asked) = (self.d.clone(), self.whose.clone(), self.clone(), id.clone(), repo.clone());
        act(async move { entity_sdk_repos::live::fetch_version(&d, &whose, &asked, &v).await }, move |read| {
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
                r.bytes(&id, repo, rel, content);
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

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { window_id, event, value } = action else {
            return;
        };
        if *window_id != self.window_id {
            return;
        }
        match event.as_str() {
            WHOSE_EVENT => {
                {
                    let mut s = self.state.borrow_mut();
                    s.whose = value.clone();
                    s.opened = None;
                }
                self.load_catalog(peers);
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
            REFRESH_EVENT => {
                let opened = self.state.borrow().opened.as_ref().map(|o| o.id.clone());
                self.load_catalog(peers);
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
        let whose = publishers(peers, &self.peer_id);
        crate::shell::dom::repos::render(container, ctx, &self.state.borrow(), &whose, &self.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_text_only_when_it_reads_as_text() {
        assert_eq!(Shown::of(b"fn main() {}\n".to_vec()), Shown::Text("fn main() {}\n".into()));
        assert_eq!(Shown::of(vec![0x89, b'P', b'N', b'G', 0, 1]), Shown::Binary(6));
        assert_eq!(Shown::of(vec![0xff, 0xfe, b'a']), Shown::Binary(3));
        assert_eq!(Shown::of(vec![b'a'; VIEW_LIMIT + 1]), Shown::TooLarge(VIEW_LIMIT + 1));
    }

    #[test]
    fn this_device_is_always_the_first_publisher() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        assert_eq!(publishers(&peers, &sys).first(), Some(&(sys.clone(), Whose::ThisDevice)));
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

    #[test]
    fn window_type_is_system_scoped() {
        let t = ReposWindow::window_type();
        assert_eq!(t.name, TYPE_NAME);
        assert!(matches!(t.scope, crate::shell::windowing::window::WindowScope::System));
    }
}
