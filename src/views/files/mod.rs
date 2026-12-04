//! Files window — one home for working with this device's own files.
//!
//! `DESIGN-2026-09-14-b`. File Transfer is about **peers** (what a device
//! offers, what I pull); Files is about **my files**: what apps kept, saves and
//! their backups, apps' working files, and what I offer. It is a query over
//! [`crate::file_kinds`], which decides what counts as a file, and every action
//! it offers has exactly one implementation somewhere else:
//!
//! - save / offer / stop offering a kept file or an offer → the app-level
//!   actions File Transfer already raises (`Action::SaveKeptFile`, …), which wake
//!   this window too (`app::shows_own_files`);
//! - backups, save files, imports → `crate::apps::saves`, shared with the Apps
//!   window's Saves panel;
//! - a working file's bytes → `crate::apps::workspace::read`.
//!
//! # Which place you were looking at IS persisted — and this doc said the
//! opposite until 2026-10-29
//!
//! It read: *"No persisted window state, deliberately: which place someone is
//! looking at is not a fact about the profile."* The reasoning behind it was
//! AP42's reused window-id slot, which [`crate::window_hydration`] now owns
//! through the `entity_type` discriminator — so the cost that sentence was
//! avoiding is paid for elsewhere, and the concession is spent (B-50).
//!
//! What changed the balance is **B-46**: before the window restore, a reload
//! emptied the surface, so *"it forgot which place I was in"* was invisible
//! underneath *"my Files window is gone"*. Now the window comes back and lands
//! you somewhere you did not choose.
//!
//! **Two different things are now kept apart, and the distinction is
//! load-bearing** — see [`FilesWindow::chosen`] and [`FilesWindow::settled`]:
//! the place a person *picked* is durable; the place this window *computed* for
//! them on an empty choice is session-only. Persisting the computed one would
//! make a witness over the persisted form change during its own hydration
//! round-trip and report `Superseded` forever (`entity_tree`'s trap, one window
//! over). The last notice stays session-only too.

pub mod output;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use entity_entity::Entity;

#[allow(unused_imports)]
use crate::action::Action;
use crate::file_kinds::{self, FileRef, Place};
#[allow(unused_imports)]
use crate::peers::Peers;
#[allow(unused_imports)]
use crate::window::{WindowId, WindowType, WindowView};
use crate::window_watch::WindowWatch;
use output::{FilesNotice, FilesOutput};

pub const TYPE_NAME: &str = "Files"; // i18n-ignore — identity key; display via window.files

/// Show a place (`value` = [`Place::key`]).
pub const PLACE_EVENT: &str = "files_place";
/// ⭐ Walk to a folder inside the current place (`value` = the `"/"`-joined path
/// from the place root; `""` is the root). `B-83`.
pub const FOLDER_EVENT: &str = "files_folder";
/// Remove a private file or a backup (`value` = [`FileRef::encode`]).
pub const REMOVE_EVENT: &str = "files_remove";
/// Download a save or a backup as a `.entitysave` file.
pub const DOWNLOAD_SAVE_EVENT: &str = "files_download_save";
/// Download an app's working file.
pub const DOWNLOAD_WORK_EVENT: &str = "files_download_work";
/// A save file was picked; its bytes are in the window's inbox.
pub const IMPORT_EVENT: &str = "files_import";
/// Files were picked or dropped for My files; they are in [`AddInbox`].
pub const ADD_EVENT: &str = "files_add";
/// Download every file in a place as one `.tar.gz` (`value` = [`Place::key`]).
pub const EXPORT_TAR_EVENT: &str = "files_export_tar";
/// Download every file in a place as one `.zip` (`value` = [`Place::key`]).
pub const EXPORT_ZIP_EVENT: &str = "files_export_zip";

/// Which plain archive a *Download all* writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    /// Opens by double-click on Windows, macOS and Linux desktops.
    Zip,
    /// What Unix tooling expects; a plain `.tar` where the engine has no gzip.
    TarGz,
}

/// Where one exported file's bytes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportSource {
    /// Already in hand (a save's state, a working file read from the store).
    Inline(Vec<u8>),
    /// In one of our own `system/content` namespaces, read by closure walk.
    Stored { namespace: &'static str, blob: entity_hash::Hash },
    /// Could not be read; the reason is reported, the file left out.
    Unreadable(String),
}

/// The archive plan for a place: `(path inside the archive, unix seconds, source)`.
pub type ExportPlan = Vec<(String, u64, ExportSource)>;

/// Bytes a file picker read, waiting for the window to act on them. The DOM
/// callback holds a clone; `handle_action` takes it. An inbox rather than an
/// `Action` carrying bytes, because the only consumer is this window.
pub type Inbox = Rc<RefCell<Option<(String, Vec<u8>)>>>;

/// Files on their way into My files: each a name and its bytes, or why the
/// bytes could not be had (too large to read, a read that failed).
pub type AddInbox = Rc<RefCell<Vec<(String, Result<Vec<u8>, String>)>>>;

/// Entity type of this window's persisted view-state. Window ids are **reused**
/// across a reload, so another window type's state can sit at this path — the
/// discriminator is what keeps it out ([`crate::window_hydration`], AP42).
pub const STATE_TYPE: &str = "app/state/files_view";

/// This window's durable view-state: **the place a person picked**, and nothing
/// else.
///
/// One field, fully persisted, which is what makes the hydration an *assign*.
/// Everything else on [`FilesWindow`] is session-only by classification, not by
/// accident: the notice is the last thing an action said, the two inboxes are
/// bytes in flight, and [`FilesWindow::settled`] is a computed fallback (see
/// the module docs for why persisting *that* would break the witness).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FilesViewState {
    /// `None` = no choice has ever been made, which is **not** the same as
    /// "My files". The difference is what lets the first open still land where
    /// the person's files actually are.
    pub chosen: Option<Place>,
}

impl FilesViewState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let mut out = Self::default();
        if let Some(map) = value.as_map() {
            for (k, v) in map {
                if k.as_text() == Some("place") {
                    // An unknown key — a place this build does not have — reads
                    // as "no choice", so the fallback runs. Refusing the whole
                    // entity would do the same thing less legibly.
                    out.chosen = v.as_text().and_then(Place::from_key);
                }
            }
        }
        out
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("place".into()),
            entity_ecf::text(self.chosen.map(Place::key).unwrap_or("")),
        )]));
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

pub struct FilesWindow {
    window_id: WindowId,
    peer_id: String,
    watch: WindowWatch,
    /// **The place the person picked** — durable, and the only thing in
    /// [`FilesViewState`]. `None` until they pick one.
    chosen: Arc<Mutex<FilesViewState>>,
    /// **The place this window computed for them** — the first place holding
    /// anything, else My files, so the window opens where the person's files are
    /// (File Transfer's *Open File Manager* is about files apps kept) and, on an
    /// empty device, where a person puts things.
    ///
    /// Sticky for the window's life but **session-only**, and both halves of
    /// that matter. Sticky, because recomputing per render would move the view
    /// out from under someone the moment a file lands in an earlier place.
    /// Session-only, because it is not a choice: persisting it would record a
    /// decision nobody made, and it changes *during* a render, which is exactly
    /// the witness that reports `Superseded` forever (module docs).
    settled: Cell<Option<Place>>,
    /// ⭐ **Which folder inside the place is open** — `""` for its root
    /// (`B-83`).
    ///
    /// ⛔ **Session-only, and deliberately NOT in [`FilesViewState`].** The
    /// state entity has exactly one field because that is what makes its
    /// hydration an *assign* rather than a merge (see the type's doc), and the
    /// distinction this window already draws decides it: *the place a person
    /// picked* is a **choice** and is durable; a folder they walked into is
    /// **navigation**. A reload lands on the chosen place at its root, which is
    /// the same thing every file manager does.
    ///
    /// ⚠ Reset when the place changes — a path from `Workspace` does not exist
    /// in `MyFiles`, and [`Self::output`] falls back to the root for any path
    /// that no longer resolves (a folder that was removed under you).
    cwd: RefCell<String>,
    /// Did [`Self::initialize`]'s synchronous read actually answer? (AP41)
    hydrated: Arc<AtomicBool>,
    /// Shared with the async keep of an added file, which reports when it lands.
    notice: Rc<RefCell<Option<FilesNotice>>>,
    #[allow(dead_code)] // read on the wasm render path
    inbox: Inbox,
    #[allow(dead_code)] // filled on the wasm render path
    adds: AddInbox,
}

impl FilesWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id,
            watch: WindowWatch::new(),
            chosen: Arc::new(Mutex::new(FilesViewState::default())),
            settled: Cell::new(None),
            cwd: RefCell::new(String::new()),
            hydrated: Arc::new(AtomicBool::new(false)),
            notice: Rc::new(RefCell::new(None)),
            inbox: Rc::new(RefCell::new(None)),
            adds: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            description: "This device's own files: kept by apps, saves, working files, offers", // i18n-ignore — dead_code
            scope: crate::window::WindowScope::Peer,
            create: |id, peer_id, pm| {
                // E2e-only, and OPT-IN by `?demo_workspace`: a workspace with a
                // nested path, the only stored shape that makes this window draw
                // a FOLDER. Seeded HERE rather than by the Apps window because a
                // gate for the folder surface opens the File Manager and nothing
                // else — and `B-91` was open precisely because no e2e reached a
                // place that has one.
                //
                // ⛔ The query flag is load-bearing: a workspace with files in it
                // changes which place this window COLD-OPENS on (`output`'s
                // first-non-empty fallback), so seeding unconditionally broke a
                // passing gate. See `views::games::ensure_demo_workspace`.
                #[cfg(all(feature = "demo-apps", target_arch = "wasm32"))]
                crate::views::games::ensure_demo_workspace(pm, peer_id);
                let mut window = FilesWindow::new(id, peer_id.to_string());
                for prefix in file_kinds::watch_prefixes(peer_id) {
                    pm.watch_prefix(&mut window.watch, peer_id, prefix);
                }
                // The cold read; `hydrate_durable` is the authoritative
                // correction. No subscription on the state path: this window is
                // its only writer and renders the choice from memory.
                window.initialize(pm);
                Box::new(window)
            },
        }
    }

    /// This window's view-state path.
    fn state_path(&self) -> String {
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    /// The cold synchronous read. Authoritative on Direct, empty on Worker and
    /// racy on Direct-IDB — [`Self::hydration_job`] is the correction (AP41).
    fn initialize(&mut self, peers: &Peers) {
        let persisted = peers
            .get_entity(&self.peer_id, &self.state_path())
            .filter(|e| e.entity_type == STATE_TYPE)
            .map(|e| FilesViewState::from_entity(&e));
        self.hydrated.store(persisted.is_some(), Ordering::SeqCst);
        if let Some(state) = persisted {
            *self.chosen.lock().unwrap() = state;
        }
    }

    /// AP41's correction, through the shared machinery. **Assign** — the one
    /// field is fully persisted, and the witness covers only [`Self::chosen`],
    /// which is the only thing the *user* can change.
    fn hydration_job(
        &self,
        peers: &Peers,
    ) -> Option<impl std::future::Future<Output = crate::window::Hydration> + 'static> {
        let adopt = self.chosen.clone();
        let witness = self.chosen.clone();
        crate::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(),
            STATE_TYPE,
            self.hydrated.clone(),
            move || witness.lock().unwrap().to_entity().data,
            move |e| *adopt.lock().unwrap() = FilesViewState::from_entity(e),
        )
    }

    #[cfg(test)]
    async fn hydrate_durable_for_test(&self, peers: &Peers) -> crate::window::Hydration {
        match self.hydration_job(peers) {
            Some(job) => job.await,
            None => crate::window::Hydration::AlreadyResolved,
        }
    }

    fn say(&self, notice: FilesNotice) {
        *self.notice.borrow_mut() = Some(notice);
        self.watch.mark_dirty();
    }

    pub fn output(&self, peers: &Peers) -> FilesOutput {
        let rows = file_kinds::list(peers, &self.peer_id);
        let counts = Place::ALL
            .iter()
            .map(|p| (*p, rows.iter().filter(|r| r.place() == *p).count()))
            .collect();
        // The person's choice wins; else the computed fallback, settled once.
        let place = self.chosen.lock().unwrap().chosen.unwrap_or_else(|| {
            self.settled.get().unwrap_or_else(|| {
                let first = Place::ALL.into_iter().find(|p| rows.iter().any(|r| r.place() == *p)).unwrap_or(Place::MyFiles);
                self.settled.set(Some(first));
                first
            })
        });
        let rows: Vec<crate::file_kinds::FileRow> = rows.into_iter().filter(|r| r.place() == place).collect();
        // ⭐ `B-83`: the place's folder tree, derived from the same rows — so the
        // chip's count, the export's contents and the list a person walks cannot
        // disagree about what is in a place (`AP83`).
        let tree = crate::file_tree::folder_of(&rows, place);
        // ⚠ A `cwd` that no longer resolves falls back to the ROOT, not to an
        // error: the folder may have been emptied by a remove, or the place may
        // have just changed. Navigation is session state and a person who finds
        // themselves at the top of the place they chose is not surprised —
        // whereas `at()` returning the root for a path it could not find would
        // show them a whole place and call it the folder they asked for, which
        // is why that function refuses and this is where the decision lives.
        let cwd = self.cwd.borrow().clone();
        let folder = match tree.at(&cwd) {
            Some(f) => f.clone(),
            None => {
                self.cwd.borrow_mut().clear();
                tree
            }
        };
        let cwd = folder.path.clone();
        FilesOutput {
            peer_id: self.peer_id.clone(),
            place,
            counts,
            rows,
            folder,
            cwd,
            notice: self.notice.borrow().clone(),
        }
    }

    fn remove(&self, peers: &Peers, file: &FileRef) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        match file {
            // The manifest goes; the bytes stay in this device's content store,
            // unlisted, until storage reclaim exists (buildout item 21) — the
            // notice says so rather than promising a delete.
            FileRef::Kept { set, app, blob_hex } => {
                writer.remove(app_paths_kept(&self.peer_id, set, app, blob_hex));
                self.say(FilesNotice::Info(crate::i18n::t("files.removed_kept", &[])));
            }
            FileRef::Mine { blob_hex } => {
                writer.remove(crate::app_paths::user_file_path(crate::app_paths::APP_ID, &self.peer_id, blob_hex));
                self.say(FilesNotice::Info(crate::i18n::t("files.removed_kept", &[])));
            }
            FileRef::Backup { set, id, stamp } => {
                crate::apps::saves::drop_backup(peers, &writer, &self.peer_id, set, id, *stamp);
                self.say(FilesNotice::Info(crate::i18n::t("saves.backup_dropped", &[])));
            }
            // Refused by `FileRef::actions`; a hand-made event is ignored.
            FileRef::Save { .. } | FileRef::Work { .. } | FileRef::Offer { .. } => {}
        }
    }

    /// A save or a backup as the bundle a `.entitysave` file holds.
    fn save_bundle(&self, peers: &Peers, file: &FileRef) -> Option<crate::apps::saves::SaveBundle> {
        match file {
            FileRef::Save { set, id } => {
                let name = crate::views::games::catalog_name(peers, &self.peer_id, set, id);
                crate::apps::saves::bundle_live(peers, &self.peer_id, set, id, &name, now_ms())
            }
            FileRef::Backup { set, id, stamp } => {
                let name = crate::views::games::catalog_name(peers, &self.peer_id, set, id);
                crate::apps::saves::bundle_backup(peers, &self.peer_id, set, id, &name, *stamp)
            }
            _ => None,
        }
    }

    fn import(&self, peers: &Peers) {
        let Some((name, bytes)) = self.inbox.borrow_mut().take() else { return };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        let outcome = crate::apps::saves::import_file(peers, &writer, &self.peer_id, &name, &bytes, now_ms());
        let msg = outcome.message();
        self.say(if outcome.is_error() { FilesNotice::Error(msg) } else { FilesNotice::Info(msg) });
    }

    /// Every file in `place`, as the archive will hold it. Sync: the bytes that
    /// need a round trip are named, not fetched ([`ExportSource::Stored`]).
    pub fn export_plan(&self, peers: &Peers, place: Place) -> ExportPlan {
        let stored = |namespace: &'static str, hex: &str| match crate::file_offer::hash_from_id(hex) {
            Ok(blob) => ExportSource::Stored { namespace, blob },
            Err(e) => ExportSource::Unreadable(e),
        };
        let writer = peers.writer_handle_for(&self.peer_id);
        file_kinds::list(peers, &self.peer_id)
            .into_iter()
            .filter(|r| r.place() == place)
            .map(|row| {
                let secs = row.when_ms.map(|ms| ms / 1000).unwrap_or(0);
                match &row.file {
                    FileRef::Mine { blob_hex } => (row.name.clone(), secs, stored(crate::user_files::NAMESPACE, blob_hex)),
                    // Under the app's name: two apps may each keep a `notes.txt`.
                    FileRef::Kept { blob_hex, .. } => {
                        (format!("{}/{}", row.owner, row.name), secs, stored(crate::kept_files::NAMESPACE, blob_hex))
                    }
                    FileRef::Offer { blob_hex } => (row.name.clone(), secs, stored(crate::file_offer::NAMESPACE, blob_hex)),
                    FileRef::Save { set, id } => {
                        let path = crate::app_paths::app_save_path(crate::app_paths::APP_ID, &self.peer_id, set, id);
                        let state = peers.get_entity(&self.peer_id, &path).map(|e| crate::apps::format::AppSave::from_entity(&e).state);
                        (format!("{set}-{id}.json"), secs, state.map(|s| ExportSource::Inline(s.into_bytes())).unwrap_or_else(|| ExportSource::Unreadable("gone".into())))
                    }
                    FileRef::Backup { set, id, stamp } => {
                        let path = crate::app_paths::app_backup_path(crate::app_paths::APP_ID, &self.peer_id, set, id, *stamp);
                        let state = peers.get_entity(&self.peer_id, &path).map(|e| crate::apps::format::AppSave::from_entity(&e).state);
                        (format!("backups/{set}-{id}-{stamp}.json"), secs, state.map(|s| ExportSource::Inline(s.into_bytes())).unwrap_or_else(|| ExportSource::Unreadable("gone".into())))
                    }
                    FileRef::Work { set, app, path } => {
                        let source = match &writer {
                            Some(w) => {
                                let prefix = crate::app_paths::app_workspace_prefix(crate::app_paths::APP_ID, &self.peer_id, set, app);
                                match crate::apps::workspace::read(w, &prefix, path) {
                                    Ok(bytes) => ExportSource::Inline(bytes),
                                    Err(why) => ExportSource::Unreadable(why.to_string()),
                                }
                            }
                            None => ExportSource::Unreadable(crate::file_offer::not_routed_message(&self.peer_id)),
                        };
                        (format!("{set}/{app}/{path}"), secs, source)
                    }
                }
            })
            .collect()
    }

    /// Download every file in `place` as one archive: a `.zip` (members stored
    /// where the engine cannot deflate), or a `.tar.gz` (a plain `.tar` on an
    /// engine without gzip). Files that cannot be read are left out and counted
    /// in the notice — never a silently short archive.
    fn export_archive(&self, peers: &Peers, place: Place, format: ArchiveFormat) {
        let plan = self.export_plan(peers, place);
        if plan.is_empty() {
            self.say(FilesNotice::Info(crate::i18n::t("files.empty", &[])));
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
                self.say(FilesNotice::Error(crate::file_offer::not_routed_message(&self.peer_id)));
                return;
            };
            let notice = self.notice.clone();
            let flag = self.watch.flag();
            let stem = format!("{}-{}", place.key(), date_stamp());
            *notice.borrow_mut() = Some(FilesNotice::Info(crate::i18n::t("files.exporting", &[("n", &plan.len().to_string())])));
            flag.mark();
            wasm_bindgen_futures::spawn_local(async move {
                let mut entries = Vec::new();
                let mut unread = 0usize;
                for (path, mtime, source) in plan {
                    let bytes = match source {
                        ExportSource::Inline(b) => Ok(b),
                        ExportSource::Stored { namespace, blob } => crate::file_offer::read_own_in(&dispatch, namespace, &blob).await,
                        ExportSource::Unreadable(why) => Err(why),
                    };
                    match bytes {
                        Ok(bytes) => entries.push(crate::archive::ArchiveEntry { path, bytes, mtime }),
                        Err(why) => {
                            tracing::warn!(path = %path, why = %why, "files export: left out a file that could not be read");
                            unread += 1;
                        }
                    }
                }
                crate::archive::unique_names(&mut entries);
                let (name, tar) = match format {
                    ArchiveFormat::Zip => {
                        let mut deflated = Vec::with_capacity(entries.len());
                        for e in &entries {
                            match crate::ops::gzip::deflate_raw(&e.bytes).await {
                                Ok(d) => deflated.push(Some(d)),
                                Err(err) => {
                                    tracing::warn!(error = ?err, "files export: no deflate here, the zip stores its files");
                                    deflated.push(None);
                                }
                            }
                        }
                        (format!("{stem}.zip"), crate::archive::write_zip(&entries, &deflated))
                    }
                    ArchiveFormat::TarGz => {
                        let tar = crate::archive::write_tar(&entries);
                        match crate::ops::gzip::gzip(&tar.bytes).await {
                            Ok(gz) => (format!("{stem}.tar.gz"), crate::archive::Archive { bytes: gz, ..tar }),
                            Err(e) => {
                                tracing::warn!(error = ?e, "files export: no gzip here, handing over a plain .tar");
                                (format!("{stem}.tar"), tar)
                            }
                        }
                    }
                };
                let left_out = unread + tar.skipped.len();
                let said = match crate::ops::download::save_bytes(&name, &tar.bytes) {
                    Ok(()) if left_out == 0 => FilesNotice::Info(crate::i18n::t(
                        "files.exported",
                        &[("name", &name), ("n", &tar.written.to_string())],
                    )),
                    Ok(()) => FilesNotice::Error(crate::i18n::t(
                        "files.exported_partial",
                        &[("name", &name), ("n", &tar.written.to_string()), ("left", &left_out.to_string())],
                    )),
                    Err(why) => FilesNotice::Error(crate::i18n::t("filetransfer.save_failed", &[("name", &name), ("why", &why)])),
                };
                *notice.borrow_mut() = Some(said);
                flag.mark();
            });
        }
    }

    /// Keep what was picked or dropped in My files. Each file is its own
    /// dispatch; the notice names the last one to land, or the first refusal.
    fn add(&self, peers: &Peers) {
        let queued: Vec<_> = self.adds.borrow_mut().drain(..).collect();
        if queued.is_empty() {
            return;
        }
        let dispatch = peers.dispatch_handle(&self.peer_id);
        for (name, got) in queued {
            let bytes = match (got, &dispatch) {
                (Err(why), _) => {
                    self.say(FilesNotice::Error(crate::i18n::t("files.add_failed", &[("name", &name), ("why", &why)])));
                    continue;
                }
                (Ok(_), None) => {
                    let why = crate::file_offer::not_routed_message(&self.peer_id);
                    self.say(FilesNotice::Error(crate::i18n::t("files.add_failed", &[("name", &name), ("why", &why)])));
                    continue;
                }
                (Ok(bytes), Some(_)) => bytes,
            };
            #[cfg(target_arch = "wasm32")]
            {
                let dispatch = dispatch.clone().expect("checked above");
                let notice = self.notice.clone();
                let flag = self.watch.flag();
                wasm_bindgen_futures::spawn_local(async move {
                    let said = match crate::user_files::keep(&dispatch, &name, &bytes).await {
                        Ok(file) => FilesNotice::Info(crate::i18n::t("files.added", &[("name", &file.name)])),
                        Err(why) => FilesNotice::Error(crate::i18n::t("files.add_failed", &[("name", &name), ("why", &why)])),
                    };
                    *notice.borrow_mut() = Some(said);
                    flag.mark();
                });
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = (name, bytes);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn download(&self, name: &str, bytes: &[u8]) {
        match crate::ops::download::save_bytes(name, bytes) {
            Ok(()) => self.say(FilesNotice::Info(crate::i18n::t("files.downloaded", &[("name", name)]))),
            Err(why) => self.say(FilesNotice::Error(crate::i18n::t(
                "filetransfer.save_failed",
                &[("name", name), ("why", &why)],
            ))),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download(&self, name: &str, _bytes: &[u8]) {
        self.say(FilesNotice::Info(crate::i18n::t("files.downloaded", &[("name", name)])));
    }
}

/// `YYYY-MM-DD` in the device's local time, for an archive's file name.
#[cfg(target_arch = "wasm32")]
fn date_stamp() -> String {
    let d = js_sys::Date::new_0();
    format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

fn app_paths_kept(peer_id: &str, set: &str, app: &str, blob_hex: &str) -> String {
    crate::app_paths::app_file_path(crate::app_paths::APP_ID, peer_id, set, app, blob_hex)
}

fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

impl WindowView for FilesWindow {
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

    /// AP41 — correct `initialize`'s cold synchronous read with an
    /// authoritative one. Called by `WindowManager::spawn` for every window;
    /// do not add a call to this window's factory.
    ///
    /// Assign — `FilesViewState` is fully persisted.
    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        crate::window_hydration::spawn_hydration(self.hydration_job(_peers));
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { event, value, .. } = action else {
            return;
        };
        match event.as_str() {
            PLACE_EVENT => {
                if let Some(place) = Place::from_key(value) {
                    // Picking a place both overrides the computed fallback and
                    // records the choice. Written only on a real change, so a
                    // click on the place already showing is not a write.
                    let mut state = self.chosen.lock().unwrap();
                    if state.chosen != Some(place) {
                        state.chosen = Some(place);
                        let entity = state.to_entity();
                        drop(state);
                        peers.dispatch_write(&self.peer_id, self.state_path(), entity);
                    }
                    // ⚠ A folder path belongs to the place it came from. Not
                    // clearing it would carry `apps/iade` from Workspace into
                    // My files, where `output`'s fallback would silently drop it
                    // — correct, but by accident and one render late.
                    self.cwd.borrow_mut().clear();
                    *self.notice.borrow_mut() = None;
                }
            }
            // ⭐ `B-83`. No validation here: an unresolvable path is handled in
            // `output`, which is the only place that knows the current tree, and
            // a second check here would be a second answer to one question.
            FOLDER_EVENT => {
                *self.cwd.borrow_mut() = value.clone();
                self.watch.mark_dirty();
            }
            REMOVE_EVENT => {
                if let Some(file) = FileRef::decode(value) {
                    self.remove(peers, &file);
                }
            }
            DOWNLOAD_SAVE_EVENT => match FileRef::decode(value).and_then(|f| self.save_bundle(peers, &f)) {
                Some(bundle) => self.download(&bundle.file_name(), &bundle.to_bytes()),
                None => self.say(FilesNotice::Error(crate::i18n::t("saves.err_no_save", &[("app", value)]))),
            },
            DOWNLOAD_WORK_EVENT => {
                if let Some(FileRef::Work { set, app, path }) = FileRef::decode(value) {
                    let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
                    let prefix = crate::app_paths::app_workspace_prefix(crate::app_paths::APP_ID, &self.peer_id, &set, &app);
                    match crate::apps::workspace::read(&writer, &prefix, &path) {
                        Ok(bytes) => {
                            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                            self.download(&name, &bytes);
                        }
                        Err(why) => self.say(FilesNotice::Error(crate::i18n::t(
                            "filetransfer.save_failed",
                            &[("name", &path), ("why", &why.to_string())],
                        ))),
                    }
                }
            }
            IMPORT_EVENT => self.import(peers),
            ADD_EVENT => self.add(peers),
            EXPORT_TAR_EVENT | EXPORT_ZIP_EVENT => {
                if let Some(place) = Place::from_key(value) {
                    let format = if event == EXPORT_ZIP_EVENT { ArchiveFormat::Zip } else { ArchiveFormat::TarGz };
                    self.export_archive(peers, place, format);
                }
            }
            _ => {}
        }
        // Every event this window receives is worth a repaint — including the
        // file picker's `ft_wake`, which carries a refusal to the status slot.
        self.watch.mark_dirty();
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::dom::DomCtx) {
        let output = self.output(peers);
        crate::dom::files::render(container, &output, ctx, self.inbox.clone(), self.adds.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::format::AppSave;
    use crate::apps::paths;
    use crate::app_paths::{self, APP_ID};

    fn event(event: &str, value: &str) -> Action {
        Action::WindowEvent { window_id: 1, event: event.into(), value: value.into() }
    }

    #[test]
    fn window_type_is_named_files() {
        assert_eq!(FilesWindow::window_type().name, "Files");
    }

    /// The window's own half of the USB flow: a picked `.entitysave` lands as
    /// the app's save, and a picked file that is not one says so.
    #[tokio::test]
    async fn a_picked_save_file_is_imported_and_a_picked_non_save_is_named_as_such() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = FilesWindow::new(1, pid.clone());

        *w.inbox.borrow_mut() = Some(("photo.jpg".into(), b"\xff\xd8\xff".to_vec()));
        w.handle_action(&event(IMPORT_EVENT, ""), &peers);
        assert!(matches!(w.notice.borrow().clone(), Some(FilesNotice::Error(_))));

        let bundle = crate::apps::saves::SaveBundle {
            set: paths::GAMES_SET.into(),
            id: "chess".into(),
            app_name: "Chess".into(),
            state: "{\"board\":\"e4\"}".into(),
            saved_at_ms: 1,
        };
        *w.inbox.borrow_mut() = Some((bundle.file_name(), bundle.to_bytes()));
        w.handle_action(&event(IMPORT_EVENT, ""), &peers);
        assert!(matches!(w.notice.borrow().clone(), Some(FilesNotice::Info(_))));
        let live = peers.get_entity(&pid, &app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"));
        assert_eq!(live.map(|e| AppSave::from_entity(&e).state), Some("{\"board\":\"e4\"}".into()));
        assert!(w.inbox.borrow().is_none(), "the inbox is emptied");
    }

    /// Seed one of an app's working files at `path` — the only place in the
    /// model with **stored** nesting, and therefore the only one that grows
    /// folders (`file_tree::path_of`).
    fn seed_work(peers: &Peers, pid: &str, app: &str, path: &str, bytes: &[u8]) {
        let entity = crate::apps::workspace::WorkFile {
            size: bytes.len() as u64,
            mode: 0,
            mtime: 0,
            blob: entity_hash::Hash::sha256_over_bytes(bytes),
        }
        .to_entity();
        let prefix = app_paths::app_workspace_prefix(APP_ID, pid, paths::APPS_SET, app);
        peers.seed_write(pid, format!("{prefix}{path}"), entity);
    }

    /// ⭐⭐ **`B-83` increment 5 — navigation, and the three ways it has to
    /// degrade.** Driven over `Workspace`, because that is where real stored
    /// paths live: `src/main.rs` has been a flat row whose *name* contained a
    /// slash, and here it is a file in a folder.
    #[tokio::test]
    async fn walking_into_a_folder_narrows_the_list_and_every_bad_path_lands_at_the_root() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        seed_work(&peers, &pid, "iade", "README.md", b"hi");
        seed_work(&peers, &pid, "iade", "src/main.rs", b"fn main() {}");
        seed_work(&peers, &pid, "iade", "src/lib/util.rs", b"pub fn u() {}");
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::Workspace.key()), &peers);

        // The root: README.md loose, and a `src/` folder. ⛔ The app is NOT a
        // folder — it is the row's `owner`.
        let out = w.output(&peers);
        assert_eq!(out.cwd, "", "a place opens at its root");
        assert_eq!(out.folder.files.len(), 1);
        assert_eq!(out.folder.files[0].name, "README.md");
        assert_eq!(out.folder.folders.len(), 1);
        assert_eq!(out.folder.folders[0].name, "src");
        // ⚠ `rows` is still the WHOLE place — the chip count and the export
        // read it, and they must not change because somebody walked into a
        // folder (`AP83`).
        assert_eq!(out.rows.len(), 3, "navigating changed what the place CONTAINS");

        // Into `src/`: one file, one more folder — and the name is the LEAF.
        w.handle_action(&event(FOLDER_EVENT, "src"), &peers);
        let out = w.output(&peers);
        assert_eq!(out.cwd, "src");
        assert_eq!(out.folder.files.len(), 1);
        assert_eq!(out.folder.files[0].name, "main.rs", "the row still shows a path, not a name");
        assert_eq!(out.folder.folders.len(), 1);
        assert_eq!(out.rows.len(), 3, "still the whole place");

        // Two deep.
        w.handle_action(&event(FOLDER_EVENT, "src/lib"), &peers);
        let out = w.output(&peers);
        assert_eq!(out.folder.files.len(), 1);
        assert_eq!(out.folder.files[0].name, "util.rs");
        assert!(out.folder.folders.is_empty());

        // ⛔ 1. A path that does not resolve lands at the root rather than
        // showing an error or an empty folder.
        w.handle_action(&event(FOLDER_EVENT, "nope/at/all"), &peers);
        let out = w.output(&peers);
        assert_eq!(out.cwd, "", "an unresolvable path did not fall back to the root");
        assert_eq!(out.folder.folders.len(), 1);

        // ⛔ 2. Changing place CLEARS the folder — a path from one place does
        // not exist in another, and carrying it would rely on the fallback
        // one render later.
        w.handle_action(&event(FOLDER_EVENT, "src"), &peers);
        assert_eq!(w.output(&peers).cwd, "src");
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        assert_eq!(w.output(&peers).cwd, "", "a folder path survived a place change");

        // ⛔ 3. The root is reachable by name, which is what the first crumb
        // sends.
        w.handle_action(&event(PLACE_EVENT, Place::Workspace.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, "src"), &peers);
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        assert_eq!(w.output(&peers).cwd, "");
    }

    /// ⛔⛔ **A flat place stays flat, through the whole window.**
    ///
    /// The first `file_tree::path_of` derived folders from a file's *address*
    /// (`{set}/{app}`), so *App files* and *Saves* opened on a folder row and
    /// the file a person came for was two clicks away — and `e2e_worker` looks
    /// for a kept file's row at the root of App files. Gated here as well as in
    /// `file_tree`, because this is the surface the e2e actually drives.
    #[tokio::test]
    async fn a_place_with_no_stored_paths_shows_its_files_at_the_root() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("live").to_entity());
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, paths::GAMES_SET, "chess", 5), AppSave::new("old").to_entity());
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::Saves.key()), &peers);

        let out = w.output(&peers);
        assert!(
            out.folder.folders.is_empty(),
            "Saves grew a folder: {:?}",
            out.folder.folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
        );
        assert_eq!(out.folder.files.len(), 2, "both the save and its backup are in front of you");
        assert_eq!(out.folder.files.len(), out.rows.len(), "the list and the place disagree");
    }

    /// ⛔ **Navigation is session-only, and the state entity still has exactly
    /// one field.** Persisting a `cwd` would add a second field to the form
    /// whose single field is what makes its hydration an *assign* — so this
    /// gate is on the entity, not on the behaviour.
    #[tokio::test]
    async fn walking_into_a_folder_writes_nothing_durable() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("live").to_entity());
        seed_work(&peers, &pid, "iade", "src/main.rs", b"fn main() {}");
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::Workspace.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, "src"), &peers);

        // ⚠ Asserted on the FORM, not on a written entity: the place choice goes
        // out through `dispatch_write`, so a synchronous read here races it —
        // and the claim is about the shape of the state, which needs no write
        // to check.
        let state = FilesViewState { chosen: Some(Place::Workspace) }.to_entity();
        let value: ciborium::Value = ciborium::from_reader(state.data.as_slice()).unwrap();
        let keys: Vec<&str> =
            value.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text()).collect();
        assert_eq!(keys, ["place"], "the view-state grew a field: {keys:?}");
        // …and a fresh window over the same tree opens at the root, whatever
        // the previous one was looking at.
        assert_eq!(w.output(&peers).cwd, "src", "this window is in a folder");
        assert_eq!(
            FilesWindow::new(1, pid).output(&peers).cwd,
            "",
            "a new window inherited a folder from somewhere"
        );
    }

    /// The archive plan names every file in a place, where its bytes are, and
    /// a path no two apps' files share.
    #[tokio::test]
    async fn an_export_plan_names_every_file_in_the_place_with_distinct_paths() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("{\"a\":1}").to_entity());
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, paths::GAMES_SET, "chess", 5_000), AppSave::new("old").to_entity());
        let w = FilesWindow::new(1, pid.clone());
        let plan = w.export_plan(&peers, Place::Saves);
        assert_eq!(
            plan,
            vec![
                ("games-chess.json".to_string(), 0, ExportSource::Inline(b"{\"a\":1}".to_vec())),
                ("backups/games-chess-5000.json".to_string(), 5, ExportSource::Inline(b"old".to_vec())),
            ]
        );
        assert!(w.export_plan(&peers, Place::MyFiles).is_empty());
    }

    #[tokio::test]
    async fn places_filter_the_rows_and_a_backup_is_removable_but_a_live_save_is_not() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("live").to_entity());
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, paths::GAMES_SET, "chess", 5), AppSave::new("old").to_entity());
        let mut w = FilesWindow::new(1, pid.clone());
        assert_eq!(w.output(&peers).place, Place::Saves, "opens on the first place that holds a file");
        assert_eq!(FilesWindow::new(1, pid.clone()).output(&Peers::new_direct()).place, Place::MyFiles,
            "an empty device opens on My files");

        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        assert!(w.output(&peers).rows.is_empty(), "a chosen place sticks, empty or not");
        w.handle_action(&event(PLACE_EVENT, Place::Saves.key()), &peers);
        let out = w.output(&peers);
        assert_eq!(out.rows.len(), 2);
        assert_eq!(out.counts.iter().find(|(p, _)| *p == Place::Saves).map(|c| c.1), Some(2));

        // A hand-made remove of the live save is ignored, not obeyed.
        w.handle_action(&event(REMOVE_EVENT, &FileRef::Save { set: paths::GAMES_SET.into(), id: "chess".into() }.encode()), &peers);
        w.handle_action(&event(REMOVE_EVENT, &FileRef::Backup { set: paths::GAMES_SET.into(), id: "chess".into(), stamp: 5 }.encode()), &peers);
        let out = w.output(&peers);
        assert_eq!(out.rows.len(), 1, "{:?}", out.rows);
        assert!(matches!(out.rows[0].file, FileRef::Save { .. }), "the live save stays");
    }

    /// **B-50.** The place a person picked comes back on the window that reopens
    /// at the same id — and it comes back even though the *computed* fallback
    /// would have chosen somewhere else, which is the case that proves the
    /// choice is what is being read and not the fallback agreeing by luck.
    #[tokio::test]
    async fn the_chosen_place_survives_a_reopen_and_overrides_the_computed_one() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // A file in Saves, so the fallback would land there.
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("live").to_entity());

        let mut w = FilesWindow::new(1, pid.clone());
        assert_eq!(w.output(&peers).place, Place::Saves, "the fallback would choose Saves");
        w.handle_action(&event(PLACE_EVENT, Place::Workspace.key()), &peers);
        drop(w);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut reopened = FilesWindow::new(1, pid.clone());
        reopened.initialize(&peers);
        assert_eq!(
            reopened.output(&peers).place,
            Place::Workspace,
            "the person's choice must win over the place this window would have computed"
        );
    }

    /// Opening the window, and looking around without picking, writes nothing —
    /// including the **computed** place, which is not a choice anybody made.
    #[tokio::test]
    async fn the_computed_place_is_never_recorded() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("live").to_entity());

        let w = FilesWindow::new(1, pid.clone());
        assert_eq!(w.output(&peers).place, Place::Saves, "the fallback ran");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(
            peers.get_entity(&pid, &app_paths::window_state_path(APP_ID, &pid, 1)).is_none(),
            "a place this window picked FOR someone is not a fact about them"
        );
    }

    /// **The witness trap, as a gate.** `settled` changing during a render must
    /// not make the hydration report `Superseded` — which is what would happen
    /// if the computed place were inside the persisted form.
    ///
    /// ⚠⚠ **This calls `hydration_job` and NOT the `hydrate_durable_for_test`
    /// wrapper, and that is the whole test.** The wrapper is an `async fn`, so
    /// calling it builds a future that has run *nothing* — `durable_hydration_job`,
    /// and with it the capture of the `before` witness, happens at the first
    /// `.await`. A `Superseded` test written through the wrapper therefore
    /// captures its witness *after* whatever the test did to provoke the race,
    /// and passes on a tree where the trap is wide open. **Measured: the first
    /// version of this test did exactly that and survived its own
    /// falsification.** The same hazard applies to the `#[cfg(test)] async fn
    /// hydrate_durable` helper the other models carry.
    #[tokio::test]
    async fn a_render_during_the_hydration_round_trip_does_not_supersede_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, paths::GAMES_SET, "chess"), AppSave::new("live").to_entity());
        peers.seed_write(
            &pid,
            app_paths::window_state_path(APP_ID, &pid, 1),
            FilesViewState { chosen: Some(Place::Offered) }.to_entity(),
        );

        let w = FilesWindow::new(1, pid.clone());
        // Deliberately NOT initialized, so there is a job to run. Built here,
        // which is what captures the `before` witness — see the doc above.
        let job = w.hydration_job(&peers).expect("an un-hydrated surface has a job");
        // A render lands mid-flight and settles the computed place.
        assert_eq!(w.output(&peers).place, Place::Saves);
        assert_eq!(
            job.await,
            crate::window::Hydration::Adopted,
            "the fallback settling is not a user change — a witness that counted it would \
             report Superseded here, forever"
        );
        assert_eq!(w.output(&peers).place, Place::Offered, "and the stored choice is adopted");
    }

    /// **AP42** — the entity in a reused slot may be another window type's.
    #[tokio::test]
    async fn another_window_types_state_in_our_slot_is_refused() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let foreign = entity_entity::Entity::new(
            crate::views::chain_trace::model::STATE_TYPE,
            FilesViewState { chosen: Some(Place::Offered) }.to_entity().data,
        )
        .expect("foreign entity well-formed");
        peers.seed_write(&pid, app_paths::window_state_path(APP_ID, &pid, 1), foreign);

        let mut w = FilesWindow::new(1, pid.clone());
        w.initialize(&peers);
        assert_eq!(w.chosen.lock().unwrap().chosen, None, "not ours, so not adopted");
        assert_eq!(
            w.hydrate_durable_for_test(&peers).await,
            crate::window::Hydration::NonePersisted,
        );
    }

    #[test]
    fn the_codec_round_trips_both_states() {
        for state in [FilesViewState::default(), FilesViewState { chosen: Some(Place::Workspace) }] {
            assert_eq!(FilesViewState::from_entity(&state.to_entity()), state);
        }
        // A place key this build does not know reads as "no choice", so the
        // fallback runs rather than the entity being refused outright.
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("place".into()),
            entity_ecf::text("the-attic"),
        )]));
        let decoded = FilesViewState::from_entity(
            &entity_entity::Entity::new(STATE_TYPE, data).expect("well-formed"),
        );
        assert_eq!(decoded.chosen, None);
    }
}
