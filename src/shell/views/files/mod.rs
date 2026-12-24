//! Files window — one home for working with this device's own files.
//!
//! `DESIGN-2026-09-14-b`. File Transfer is about **peers** (what a device
//! offers, what I pull); Files is about **my files**: what apps kept, saves and
//! their backups, apps' working files, and what I offer. It is a query over
//! [`crate::domain::files::file_kinds`], which decides what counts as a file, and every action
//! it offers has exactly one implementation somewhere else:
//!
//! - save / offer / stop offering a kept file or an offer → the app-level
//!   actions File Transfer already raises (`Action::SaveKeptFile`, …), which wake
//!   this window too (`app::shows_own_files`);
//! - backups, save files, imports → `crate::domain::apps::saves`, shared with the Apps
//!   window's Saves panel;
//! - a working file's bytes → `crate::domain::apps::workspace::read`.
//!
//! # Which place you were looking at IS persisted — and this doc said the
//! opposite until 2026-10-29
//!
//! It read: *"No persisted window state, deliberately: which place someone is
//! looking at is not a fact about the profile."* The reasoning behind it was
//! AP42's reused window-id slot, which [`crate::shell::windowing::window_hydration`] now owns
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

use crate::adapters::entity::dispatch_ext::DispatchExt;

pub mod output;
pub mod shared;
pub mod upload;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use entity_entity::Entity;

#[allow(unused_imports)]
use crate::shell::action::Action;
use crate::domain::files::file_kinds::{self, FileRef, Place};
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};
use crate::adapters::entity::window_watch::WindowWatch;
use output::{FilesNotice, FilesOutput};

pub const TYPE_NAME: &str = "Files"; // i18n-ignore — identity key; display via window.files

/// Where the person's folders live under their peer (`APP-CONVENTION-FILES`
/// F-1: `files/{id}/`) — what [`folder_target`] addresses and `aim` decodes.
pub const FOLDER_SEGMENT: &str = "/files";

/// The address that opens one of the person's folders in this window.
pub fn folder_target(peer: &str, folder_id: &str) -> crate::base::entity_ref::EntityRef {
    crate::base::entity_ref::EntityRef::live(peer, format!("{FOLDER_SEGMENT}/{folder_id}"))
}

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
/// ⭐ Make one of the person's folders (`value` = the label a person typed).
/// `APP-CONVENTION-FILES` F-1, `B-106`.
pub const NEW_FOLDER_EVENT: &str = "files_new_folder";
/// ⭐⭐ **Share the open folder with a peer, or stop** — `APP-CONVENTION-FILES`
/// F-7's share attachment, and `B-9`'s rule in product form (*privacy is a
/// grant, never a type, a namespace or a prefix*). `value` = `"add|{peer}"` or
/// `"drop|{peer}"`.
///
/// ⛔ The verb rides the value rather than being two events, because both are
/// one read-modify-write over **one** share record — two code paths over the
/// same audience list is two things that can disagree about it.
pub const SHARE_FOLDER_EVENT: &str = "files_share_folder";
/// Which peer the share picker is pointing at (`value` = the peer id). Session
/// state: a picker's position is not a fact about the profile.
pub const SHARE_TARGET_EVENT: &str = "files_share_target";
/// ⭐ Which role the share picker will invite with (`value` = `view` | `edit`,
/// 11-29 (b)). Session state, for [`SHARE_TARGET_EVENT`]'s reason. *Can view*
/// until the person picks otherwise: the fail-closed default.
pub const SHARE_ROLE_EVENT: &str = "files_share_role";
/// Download every file in a place as one `.zip` (`value` = [`Place::key`]).
pub const EXPORT_ZIP_EVENT: &str = "files_export_zip";
/// ⭐ `B-131` — download one folder, everything under it, as a `.zip`
/// (`value` = the folder's path in the place, as a crumb carries it).
pub const EXPORT_FOLDER_EVENT: &str = "files_export_folder";
/// ⭐ `B-131` — open the inline form at the foot: `"new-folder"`,
/// `"rename|{entry}"`, `"delete|{entry}"`, `"openwith|{entry}"`, `"access|{entry}"`,
/// or `""` to close it.
pub const FORM_EVENT: &str = "files_form";
/// ⭐ `B-128` item 2: take an app's permission back (`value` =
/// [`output::AccessRow::key`], `{app_key}|{handle}`). HOST-FILES §3.
pub const TAKE_BACK_EVENT: &str = "files_take_back";
/// Open the file the open *Open with…* form names with this app (`value` = the
/// app's selection key). HOST-FILES §8.
pub const OPEN_WITH_EVENT: &str = "files_open_with";
/// Rename what the open rename form names (`value` = the new name).
pub const RENAME_EVENT: &str = "files_rename";
/// Make a directory at the Files Hub's top a folder of its own (`value` = the
/// [`output::Entry::Dir`] as encoded). `B-232` item 8.
pub const LIFT_EVENT: &str = "files_lift";
/// Name the person the open *what do you call them?* form asks about
/// (`value` = the name; empty forgets it). `B-232` item 7.
pub const NAME_PEER_EVENT: &str = "files_name_peer";
/// Delete what the open delete form names — the confirm press (`value` = the
/// [`output::Entry`] as encoded, so a press acts on what was asked about).
pub const DELETE_EVENT: &str = "files_delete";
/// Move: `"start|{entry}"` picks it up, `"here"` puts it down in the folder
/// being shown, `"cancel"` drops the move.
pub const MOVE_EVENT: &str = "files_move";
/// Find by name across every folder of the place (`value` = the words).
pub const SEARCH_EVENT: &str = "files_search";
/// Find by kind (`value` = [`crate::base::file_types::Find::key`], or `""` for any).
pub const FIND_EVENT: &str = "files_find";
/// ⭐ `B-148`: `"go"` starts the batch the person was asked about, `"stop"` ends
/// the running one at its next file.
pub const UPLOAD_EVENT: &str = "files_upload";

/// What a person calls a place — the sidebar entry and the root crumb.
pub fn place_label(place: Place) -> String {
    crate::i18n::t(
        match place {
            Place::MyFiles => "files.place_hub",
            Place::AppFiles => "files.place_app_files",
            Place::Saves => "files.place_saves",
            Place::Workspace => "files.place_workspace",
            Place::Offered => "files.place_offered",
        },
        &[],
    )
}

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
    /// In one of our own `system/content` namespaces, read by closure walk.
    Stored { namespace: &'static str, blob: entity_hash::Hash },
    /// In one of the person's folders: that folder's namespace, then the legacy
    /// one (`person_files::read_blob`, `B-187`).
    InFolder { folder: String, blob: entity_hash::Hash },
    /// An app's working file, read with `workspace::read_loaded` when the
    /// archive is built (an await: a chunk may be on disk, not in memory).
    Work { prefix: String, path: String },
    /// An app save (or backup) at `path`, read with `DispatchHandle::load_at` when
    /// the archive is built: a large save is on disk, and a synchronous read of
    /// it answered "gone" (`B-153`).
    Save { path: String },
    /// Could not be read; the reason is reported, the file left out.
    Unreadable(String),
}

/// The archive plan for a place: `(path inside the archive, unix seconds, source)`.
pub type ExportPlan = Vec<(String, u64, ExportSource)>;

/// Hand bytes to the browser as a download. Native: nothing to hand them to.
fn save_file_bytes(name: &str, bytes: &[u8]) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    return crate::adapters::entity::ops::download::save_bytes(name, bytes);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (name, bytes);
        Ok(())
    }
}

/// Bytes a file picker read, waiting for the window to act on them. The DOM
/// callback holds a clone; `handle_action` takes it. An inbox rather than an
/// `Action` carrying bytes, because the only consumer is this window.
pub type Inbox = Rc<RefCell<Option<(String, Vec<u8>)>>>;

/// Files on their way into the Files Hub, **as handles, not bytes** (`B-148`):
/// each is read on its turn by [`upload::run`].
pub type AddInbox = Rc<RefCell<Vec<upload::Pending>>>;

/// How often a running upload batch repaints the window (`B-148`). Each landed
/// file used to rebuild the whole listing, which is O(n) per file and O(n²) over
/// a folder's worth (`render_cost_while_uploading`: renders were 10.4 s of a
/// 13.1 s 1,500-file batch natively, and the browser's slowest page round trip
/// was 5.4 s). A counter that moves once a second reads as live.
#[cfg(target_arch = "wasm32")]
const UPLOAD_REPAINT_MS: f64 = 1_000.0;

/// Entity type of this window's persisted view-state. Window ids are **reused**
/// across a reload, so another window type's state can sit at this path — the
/// discriminator is what keeps it out ([`crate::shell::windowing::window_hydration`], AP42).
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

    pub fn to_entity(self) -> Entity {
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
    /// ⭐ Which peer the folder-share picker points at. **Session-only**, for
    /// `cwd`'s reason: where a picker is pointing is navigation, not a choice
    /// about the profile.
    share_target: RefCell<String>,
    /// ⭐ Does the share picker invite as *Can edit*? Session-only, as `share_target`.
    share_edit: Cell<bool>,
    /// ⭐⭐ An invitation to the WHOLE Files Hub, held for its yes (`add|pid`
    /// or `add-edit|pid`). Session-only; any navigation drops it.
    share_confirm: RefCell<Option<String>>,
    /// Did [`Self::initialize`]'s synchronous read actually answer? (AP41)
    hydrated: Arc<AtomicBool>,
    /// Shared with the async keep of an added file, which reports when it lands.
    notice: Rc<RefCell<Option<FilesNotice>>>,
    /// A folder-share change being answered from the tree (`B-176` item 4).
    share_ack: Rc<RefCell<Option<crate::shell::monitor::save_ack::ShareAck>>>,
    /// The save mark for the action being handled, taken BEFORE its writes
    /// ([`crate::shell::monitor::save_ack::Written`]); [`Self::say_saved`] reads it.
    save_mark: RefCell<Option<crate::shell::monitor::save_ack::Written>>,
    /// ⭐ `B-148`: **closed while an upload batch runs**, so the folder's own
    /// writes stop rebuilding this window once per landed file — the batch
    /// repaints on its own clock instead ([`UPLOAD_REPAINT_MS`]) and once at
    /// the end. Gates only the `files/` domain subscription.
    upload_gate: crate::adapters::entity::window_watch::RebuildGate,
    inbox: Inbox,
    adds: AddInbox,
    /// ⭐ `B-148`: the running upload, and a big one waiting on the person's yes.
    upload: Rc<upload::Batch>,
    held: RefCell<Vec<upload::Pending>>,
    /// ⭐ *Shared with me* — session-only, and shared with the loads that fill
    /// it ([`shared`]).
    shared: Rc<RefCell<shared::SharedState>>,
    /// ⭐ `B-131` — the inline form at the foot, the thing picked up to move, and
    /// what is being searched for. All navigation, so all session-only, for
    /// `cwd`'s reason.
    form: RefCell<Option<output::Form>>,
    moving: RefCell<Option<output::Entry>>,
    search: RefCell<String>,
    find: Cell<Option<crate::base::file_types::Find>>,
    /// Releases *Open with* has asked for this session (`{publisher}:{hex}`),
    /// so a render does not ask twice — the Apps window's `refreshed` rule.
    releases_asked: Rc<RefCell<std::collections::BTreeSet<String>>>,
    /// The asked releases whose fetch ENDED without one — withheld, refused,
    /// or out of retries. Not pending any more, or the note waits forever on
    /// a catalog an earlier deployment left behind.
    releases_failed: Rc<RefCell<std::collections::BTreeSet<String>>>,
    /// Kept folders whose engine conflicts this window has subscribed
    /// (`D27`). Subscription bookkeeping, not state: see
    /// [`FilesWindow::watch_kept_conflicts`].
    conflicts_watched: std::collections::BTreeSet<String>,
    /// ⭐ The conflict being compared — `(folder id, view)`. Session-only, and
    /// shared with the read that fills it (`B-136`).
    compare: Rc<RefCell<Option<(String, output::CompareView)>>>,
    /// When `tick` last looked for a newly kept folder (ms, wasm clock).
    kept_checked_at: f64,
}

/// One release, as *Open with* keys it: `{publisher}:{hex}`.
fn release_key(app: &crate::domain::apps::launcher::LauncherApp, hash: &entity_hash::Hash) -> String {
    format!("{}:{}", app.publisher, hash.to_hex())
}

/// Is the app with this R12 key running in this tab with its files hosted?
#[cfg(target_arch = "wasm32")]
fn app_running(app_key: &str) -> bool {
    crate::shell::dom::app_fs::is_running(app_key)
}
#[cfg(not(target_arch = "wasm32"))]
fn app_running(_app_key: &str) -> bool {
    false
}

/// [`FilesWindow`]'s notice line as a [`crate::shell::monitor::save_ack::NoticeSlot`].
struct FilesSlot {
    notice: Rc<RefCell<Option<FilesNotice>>>,
    dirty: crate::adapters::entity::window_watch::DirtyFlag,
}

/// [`FilesWindow::saying`]'s result: say a flow's outcome against its mark.
struct Saying {
    written: crate::shell::monitor::save_ack::Written,
    slot: FilesSlot,
}

impl Saying {
    /// A done notice once its writes are on disk (*Saving…* until then, *Not
    /// saved yet* while the disk refuses, *not saved* for a refusal); an error
    /// at once.
    fn say(self, said: FilesNotice) {
        match said {
            FilesNotice::Info(done) => crate::shell::monitor::save_ack::acknowledge(self.written.again(), done, self.slot),
            FilesNotice::Error(why) => crate::shell::monitor::save_ack::NoticeSlot::show(&self.slot, why, true),
        }
    }
}

impl crate::shell::monitor::save_ack::NoticeSlot for FilesSlot {
    fn key(&self) -> usize {
        Rc::as_ptr(&self.notice) as *const () as usize
    }

    fn current(&self) -> Option<String> {
        self.notice.borrow().as_ref().map(|n| match n {
            FilesNotice::Info(t) | FilesNotice::Error(t) => t.clone(),
        })
    }

    fn show(&self, text: String, is_error: bool) {
        *self.notice.borrow_mut() = Some(if is_error { FilesNotice::Error(text) } else { FilesNotice::Info(text) });
        self.dirty.mark();
    }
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
            share_target: RefCell::new(String::new()),
            share_edit: Cell::new(false),
            share_confirm: RefCell::new(None),
            hydrated: Arc::new(AtomicBool::new(false)),
            notice: Rc::new(RefCell::new(None)),
            share_ack: Rc::new(RefCell::new(None)),
            save_mark: RefCell::new(None),
            upload_gate: crate::adapters::entity::window_watch::RebuildGate::open(),
            inbox: Rc::new(RefCell::new(None)),
            adds: Rc::new(RefCell::new(Vec::new())),
            upload: Rc::new(upload::Batch::default()),
            held: RefCell::new(Vec::new()),
            shared: Rc::new(RefCell::new(shared::SharedState::default())),
            form: RefCell::new(None),
            moving: RefCell::new(None),
            search: RefCell::new(String::new()),
            find: Cell::new(None),
            releases_asked: Rc::new(RefCell::new(std::collections::BTreeSet::new())),
            releases_failed: Rc::new(RefCell::new(std::collections::BTreeSet::new())),
            conflicts_watched: std::collections::BTreeSet::new(),
            compare: Rc::new(RefCell::new(None)),
            kept_checked_at: 0.0,
        }
    }

    /// ⛔⛔ **`D27` for every kept folder, including one kept AFTER this window
    /// opened.** The panel reads the engine's open conflicts synchronously
    /// ([`crate::domain::files::folder_sync::conflicts`]); on the Worker arm that read sees
    /// only a subscribed prefix. Subscribing once, at construction, left a
    /// folder kept from this very window with a cold mirror — and the cost was
    /// not a stale panel: the kernel reported `merged_with_conflicts`, the panel
    /// showed none and said *up to date*, the owner's follow-back then
    /// fast-forwarded onto the merge, and the other side's edit was gone with
    /// nothing shown to either person (`B-123`, `MODE=worker`, 2026-11-12).
    /// A late `observe` snapshots what is already there, so this backfills.
    fn watch_kept_conflicts(&mut self, peers: &Peers) {
        for (id, _) in crate::domain::files::folder_sync::members(peers, &self.peer_id) {
            if self.conflicts_watched.insert(id.clone()) {
                peers.watch_prefix(&mut self.watch, &self.peer_id, crate::domain::files::folder_sync::conflicts_prefix(&self.peer_id, &id));
                // Which side is ours is a note the sync writes just after the record lands (REVISION 4.0
                // names no side; core-rust `-21-e` §1.4): without it a render between the two labels the
                // sides by the shown edit and never corrects.
                let sides = crate::app_paths::conflict_sides_prefix(crate::app_paths::CONVENTION_NS, &self.peer_id, &id);
                peers.watch_prefix(&mut self.watch, &self.peer_id, sides);
                self.watch.mark_dirty();
            }
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::Peer,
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
                crate::shell::views::games::ensure_demo_workspace(pm, peer_id);
                let mut window = FilesWindow::new(id, peer_id.to_string());
                let domain = crate::domain::files::person_files::watch_prefixes(peer_id);
                for prefix in file_kinds::watch_prefixes(peer_id) {
                    let gate = domain.contains(&prefix).then(|| window.upload_gate.clone());
                    pm.watch_prefix_gated(&mut window.watch, peer_id, prefix, gate);
                }
                // ⛔ `D27` — *who can see this folder* is read synchronously
                // from the share set, so this window subscribes the shares
                // prefix. Without it the sharing panel reads empty on the
                // Worker arm and would tell a person a shared folder is
                // private. ⚠ The *write* path does not rely on this read (it
                // uses an awaited one — see `share_folder`); this is what makes
                // the DISPLAY live, and the Sharing window withdrawing a share
                // repaints here.
                pm.watch_prefix(
                    &mut window.watch,
                    peer_id,
                    crate::app_paths::shares_prefix(crate::app_paths::APP_ID, peer_id),
                );
                // What a share verb's answer is read from (`ShareAck`).
                for prefix in crate::domain::share::status_watch_prefixes(peer_id) {
                    pm.watch_prefix(&mut window.watch, peer_id, prefix);
                }
                // ⛔ `D27` again, and **the census caught this one rather than a
                // person** (`tests/worker_read_coverage_census.rs`): the share
                // picker's candidate list reads the **connections** registry,
                // which lives on the SYSTEM peer whichever peer this window is
                // bound to. Without this the picker is silently empty on the
                // Worker arm — *"you have no devices to share with"* told to
                // somebody who has them, which is Chat's own bug one window
                // over. ⚠ Not satisfiable by another window subscribing it:
                // that is the bug class, not the fix.
                let sys_pid = pm.system_peer_id().to_string();
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // ⭐ `D27`: the names a person gave peers (`B-232` item 7), read by
                // every row that names someone.
                pm.watch_prefix(&mut window.watch, &sys_pid, crate::app_paths::peer_names_prefix(crate::app_paths::APP_ID, &sys_pid));
                // ⭐ `D27` for the kept-folder panel: which folders this peer
                // pulls from which members, what their last sync found, and the engine's
                // open conflicts for each — and for a folder kept later, from
                // `tick` and after every action (`watch_kept_conflicts`).
                pm.watch_prefix(&mut window.watch, peer_id, crate::domain::files::folder_sync::members_prefix(peer_id));
                // ⭐ `D27`: every app's grant — each row's *Apps* (`B-128` item 2).
                pm.watch_prefix(&mut window.watch, peer_id, crate::domain::apps::app_fs::all_grants_prefix(peer_id));
                pm.watch_prefix(&mut window.watch, peer_id, crate::app_paths::folder_origin_prefix(crate::app_paths::APP_ID, peer_id));
                pm.watch_prefix(&mut window.watch, peer_id, crate::domain::files::folder_sync::status_prefix(peer_id));
                // *Syncing…* is memory, not the tree (`is_syncing`).
                crate::domain::files::folder_sync::watch_syncing(window.watch.flag());
                window.watch_kept_conflicts(pm);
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
    ) -> Option<impl std::future::Future<Output = crate::shell::windowing::window::Hydration> + 'static> {
        let adopt = self.chosen.clone();
        let witness = self.chosen.clone();
        crate::shell::windowing::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(),
            STATE_TYPE,
            self.hydrated.clone(),
            move || witness.lock().unwrap().to_entity().data,
            {
                let s = self.chosen.clone();
                move || s.lock().unwrap().to_entity()
            },
            move |e| *adopt.lock().unwrap() = FilesViewState::from_entity(e),
        )
    }

    #[cfg(test)]
    async fn hydrate_durable_for_test(&self, peers: &Peers) -> crate::shell::windowing::window::Hydration {
        match self.hydration_job(peers) {
            Some(job) => job.await,
            None => crate::shell::windowing::window::Hydration::AlreadyResolved,
        }
    }

    fn say(&self, notice: FilesNotice) {
        *self.notice.borrow_mut() = Some(notice);
        self.watch.mark_dirty();
    }

    /// Say `done` about the writes this action queued — once they are **on
    /// disk** (`DESIGN-2026-11-16-b` §1b), *Saving…* until then — against the
    /// mark [`WindowView::handle_action`] took before them.
    fn say_saved(&self, peers: &Peers, done: String) {
        let written = match self.save_mark.borrow().as_ref() {
            Some(mark) => mark.again(),
            None => peers.written_so_far(&self.peer_id),
        };
        crate::shell::monitor::save_ack::acknowledge(written, done, self.notice_slot());
    }

    /// ⭐ For a flow that writes **later, in a spawned task**: a mark taken now,
    /// before any of its writes, and the notice line — so its outcome is said
    /// once the disk has it ([`Saying::say`]). A dispatched write is kept before
    /// it answers; the mark is for any L0 write the flow makes beside it, which
    /// the store still queues.
    fn saying(&self, peers: &Peers) -> Saying {
        Saying { written: peers.written_so_far(&self.peer_id), slot: self.notice_slot() }
    }

    /// Carry out a change planned from this window's snapshot, then say `done`
    /// once it is on disk — or why it was refused, naming `name`.
    ///
    /// ⛔ The change creates at its new paths (`B-193` R2): a file bound there
    /// since the snapshot was taken refuses it, never is written over.
    fn apply(&self, peers: &Peers, fs: &PeersFs<'_>, change: crate::domain::apps::app_fs::Change, done: String, name: String) {
        let (saying, writer) = (self.saying(peers), fs.writer.clone());
        crate::adapters::entity::dispatch_ext::run_local(async move {
            saying.say(match crate::domain::apps::app_fs::apply(&writer, change).await {
                Ok(()) => FilesNotice::Info(done),
                Err(r) => FilesNotice::Error(reason_text(&r, &name)),
            });
        });
    }

    /// The notice line, where a save's outcome lands once it is on disk.
    fn notice_slot(&self) -> FilesSlot {
        FilesSlot { notice: self.notice.clone(), dirty: self.watch.flag() }
    }

    pub fn output(&self, peers: &Peers) -> FilesOutput {
        let rows = file_kinds::list(peers, &self.peer_id);
        let counts = Place::ALL
            .iter()
            .map(|p| (*p, rows.iter().filter(|r| r.place() == *p).count()))
            .collect();
        let place = self.showing_place(&rows);
        let rows: Vec<crate::domain::files::file_kinds::FileRow> = rows.into_iter().filter(|r| r.place() == place).collect();
        // ⭐ `B-83`: the place's folder tree, derived from the same rows — so the
        // chip's count, the export's contents and the list a person walks cannot
        // disagree about what is in a place (`AP83`).
        let mut tree = crate::domain::files::file_tree::folder_of(&rows, place);
        // ⭐⭐ `B-106` step 2: the person's folders, which a row-derived tree
        // cannot produce on its own — an EMPTY folder has no rows, and a label
        // is not a path. Only in *My files*, which is the place the person's own
        // files are a lens over.
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        // Each folder's link paths: a folder row counts them as it counts its
        // files (`AP83`: the row says what opening it shows).
        let mut link_rels: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        let folder_labels = if place == Place::MyFiles {
            let listed = crate::domain::files::person_files::list_folders(peers, &self.peer_id);
            // ⭐ `B-131`: empty directories, which no file row can produce —
            // nor can a link, so a directory holding only links is one too.
            for f in &listed {
                let listing = crate::domain::files::person_files::read_folder(peers, &self.peer_id, &f.id);
                let link_dirs = listing.links.iter().filter_map(|(rel, _)| rel.rsplit_once('/').map(|(d, _)| d.to_string()));
                for dir in listing.empty_directories.into_iter().chain(link_dirs) {
                    crate::domain::files::file_tree::add_folder_path(&mut tree, &format!("{}/{dir}", f.id));
                }
                link_rels.insert(f.id.clone(), listing.links.into_iter().map(|(rel, _)| rel).collect());
            }
            let labels = crate::domain::files::person_files::display_labels(&listed);
            crate::domain::files::file_tree::label_folders(&mut tree, &labels);
            // ⭐ `S-2`: the root folder's contents are the top of My files.
            if let Some(root) = &root {
                crate::domain::files::file_tree::lift_root(&mut tree, root);
            }
            labels
        } else {
            Vec::new()
        };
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
        // F-8's report, for the folder a person is actually looking into.
        let open = (place == Place::MyFiles)
            .then(|| self.open_folder(&cwd, &folder_labels, root.as_deref()))
            .flatten();
        let listing = open.as_ref().map(|(id, _)| crate::domain::files::person_files::read_folder(peers, &self.peer_id, id));
        let unreadable = listing.as_ref().map(|l| l.unreadable.clone()).unwrap_or_default();
        let folder_sharing = open.as_ref().map(|(id, within)| {
            let mut s = self.folder_sharing(peers, id, &folder_labels);
            s.is_root = root.as_deref() == Some(id.as_str());
            s.within = within.trim_matches('/').to_string();
            s.files = listing.as_ref().map(|l| l.files.len() + l.links.len()).unwrap_or(0);
            s
        });
        let kept = crate::domain::files::folder_sync::members(peers, &self.peer_id);
        // ⭐ *Syncs with Ana* under a folder this peer syncs with someone, so two
        // folders labelled alike are told apart (`DESIGN-2026-11-29-a` §7). From
        // the member records, which are symmetric ("no member is its origin"),
        // so it names who it is synced with, never who made it — and ⛔ never
        // *Shared with*: only a *Can edit* person has a member record, so that
        // word left out every viewer (`AP83`, the 11-29 review).
        let mut synced_with: Vec<(String, Vec<String>)> = Vec::new();
        for (id, remote) in &kept {
            let name = crate::shell::views::display_name(peers, remote);
            match synced_with.iter_mut().find(|(f, _)| f == id) {
                Some((_, names)) => names.push(name),
                None => synced_with.push((id.clone(), vec![name])),
            }
        }
        let mut browse = self.browse(place, &rows, &folder, &cwd, &folder_labels, root.as_deref());
        for item in browse.items.iter_mut() {
            let (Some(path), Some(n)) = (&item.open_path, item.count.as_mut()) else { continue };
            let Some((id, within)) = self.open_folder(path, &folder_labels, root.as_deref()) else { continue };
            let below = format!("{}/", within.trim_matches('/'));
            *n += link_rels.get(&id).map_or(0, |rels| rels.iter().filter(|r| below == "/" || r.starts_with(&below)).count());
        }
        // ⭐ `B-328` step 1b: the links directly in the open level, after its
        // files. Listed by every reader since step 1 and drawn here; a search
        // finds files, so a search shows none.
        if let (Some((_, within)), Some(listing)) = (&open, &listing) {
            if browse.search.is_empty() && browse.find.is_none() {
                let within = within.trim_matches('/');
                browse.items.extend(listing.links.iter().filter_map(|(rel, target)| {
                    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
                    (dir == within).then(|| output::Item {
                        entry: None,
                        name: name.to_string(),
                        group: crate::base::file_types::Group::Other,
                        size: 0,
                        count: None,
                        when_ms: None,
                        detail: Some(crate::i18n::t("files.link_to", &[("target", &String::from_utf8_lossy(target))])),
                        open_path: None,
                        row: None,
                        apps: 0,
                        link: Some(String::from_utf8_lossy(target).into_owned()),
                        conflict: false,
                    })
                }));
            }
        }
        for item in browse.items.iter_mut().filter(|i| i.detail.is_none()) {
            if let Some((_, names)) = synced_with.iter().find(|(id, _)| Some(id.as_str()) == item.open_path.as_deref()) {
                item.detail = Some(crate::i18n::t("files.synced_with", &[("names", &names.join(", "))])); // i18n-ignore — a separator between names
            }
        }
        // ⭐ `B-372`: a file whose conflict is open here links to it (operator, 12-12 (b)). Both members
        // of a synced folder can hold one on the same path, and the one whose own edit the merge
        // displaced otherwise sees only the other side's bytes. One read per synced folder the rows
        // come from.
        let mut open_conflicts: Vec<(String, Vec<String>)> = Vec::new();
        for item in browse.items.iter_mut() {
            let (folder, rel) = match &item.entry {
                Some(output::Entry::File(FileRef::InFolder { folder, rel })) => (folder.clone(), rel.clone()),
                _ => continue,
            };
            if !kept.iter().any(|(id, _)| *id == folder) {
                continue;
            }
            if !open_conflicts.iter().any(|(f, _)| *f == folder) {
                let paths = crate::domain::files::folder_sync::conflicts(peers, &self.peer_id, &folder)
                    .into_iter()
                    .map(|c| c.path)
                    .collect();
                open_conflicts.push((folder.clone(), paths));
            }
            item.conflict = open_conflicts.iter().any(|(f, paths)| *f == folder && paths.contains(&rel));
        }
        if let Some(output::Form::OpenWith { name, .. }) = &browse.form {
            browse.open_with = Some(self.open_with_choices(peers, name));
        }
        // ⭐ `B-128` item 2: which rows an app may open, and — with the form
        // open — which apps, by the names the launcher shows.
        if let Some(fs) = self.fs(peers) {
            let grants = crate::domain::apps::app_fs::all_grants(&fs, &self.peer_id);
            for item in browse.items.iter_mut() {
                if let Some((folder, at)) = item.entry.as_ref().and_then(output::Entry::granted_at) {
                    item.apps = crate::domain::apps::app_fs::grants_at(&grants, folder, at).count();
                }
            }
            if let Some(output::Form::AppAccess { entry, .. }) = &browse.form {
                if let Some((folder, at)) = entry.granted_at() {
                    let launcher = crate::shell::views::games::resolve_launcher(peers, &self.peer_id);
                    browse.access = crate::domain::apps::app_fs::grants_at(&grants, folder, at)
                        .map(|(key, g)| output::AccessRow {
                            app: launcher
                                .apps
                                .iter()
                                .find(|a| a.state_key() == *key)
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| crate::i18n::t("files.access_unknown_app", &[])),
                            edit: g.mode == crate::domain::apps::app_fs::Mode::Write,
                            key: format!("{key}|{}", g.handle),
                        })
                        .collect();
                    browse.access.sort_by_key(|r| r.app.to_lowercase());
                }
            }
        }
        // The folder's own facts — its sync, its keep-both rule — are at its
        // top; below it the sharing panel says which folder they belong to.
        let at_top = open.as_ref().is_some_and(|(_, within)| within.trim_matches('/').is_empty());
        let keep_both = open.as_ref().filter(|_| at_top).and_then(|(id, _)| {
            let synced = kept.iter().any(|(kid, _)| kid == id)
                || folder_sharing.as_ref().is_some_and(|s| s.shared_with.iter().any(|p| p.can_edit));
            synced.then(|| self.keep_both_view(peers, id))
        });
        FilesOutput {
            peer_id: self.peer_id.clone(),
            place,
            counts,
            rows,
            #[cfg(test)]
            folder,
            cwd,
            #[cfg(test)]
            folder_labels,
            folder_sharing,
            unreadable,
            notice: self.notice.borrow().clone(),
            browse,
            shared: {
                let state = self.shared.borrow();
                state.showing.then(|| {
                    let mut out =
                        shared::SharedOutput::from_state(&state, |pid| crate::shell::views::display_name(peers, pid));
                    // One id at every member: the folder is ours already when we
                    // pull it from them.
                    out.open_kept_as = out.open.as_ref().map(|(o, _)| &o.folder).and_then(|f| {
                        kept.iter().any(|(id, remote)| *id == f.folder_id && *remote == f.owner).then(|| f.folder_id.clone())
                    });
                    out
                })
            },
            kept: open.as_ref().filter(|_| at_top).and_then(|(id, _)| {
                let members: Vec<output::MemberSync> = kept
                    .iter()
                    .filter(|(kid, _)| kid == id)
                    .map(|(_, remote)| output::MemberSync {
                        peer_id: remote.clone(),
                        name: crate::shell::views::display_name(peers, remote),
                        status: crate::domain::files::folder_sync::status(peers, &self.peer_id, id, remote),
                    })
                    .collect();
                if members.is_empty() {
                    return None;
                }
                let conflicts = crate::domain::files::folder_sync::conflicts(peers, &self.peer_id, id);
                // A comparison outlives its conflict only until the next render.
                let compare = self
                    .compare
                    .borrow()
                    .as_ref()
                    .filter(|(f, c)| f == id && conflicts.iter().any(|x| x.path == c.path))
                    .map(|(_, c)| c.clone());
                Some(output::KeptView {
                    folder_id: id.clone(),
                    from_name: members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", "),
                    made_here: crate::domain::files::folder_sync::origin_of(peers, &self.peer_id, id).is_none(),
                    members,
                    syncing: crate::domain::files::folder_sync::is_syncing(id),
                    conflicts,
                    compare,
                })
            }),
            keep_both,
        }
    }

    /// The open folder's keep-both rule and pairs (`B-136` §2). L0 reads of our
    /// own folder, which the window already watches.
    fn keep_both_view(&self, peers: &Peers, folder_id: &str) -> output::KeepBothView {
        use crate::domain::files::person_files::{folder_record_path, merge_rule_path, rule_keeps_both};
        let rule = peers.get_entity(&self.peer_id, &merge_rule_path(&self.peer_id, folder_id));
        let record = peers.get_entity(&self.peer_id, &folder_record_path(&self.peer_id, folder_id));
        let pairs = crate::domain::files::folder_sync::keep_both_pairs(&crate::domain::files::person_files::read_folder(peers, &self.peer_id, folder_id).files);
        let compare = self
            .compare
            .borrow()
            .as_ref()
            .filter(|(f, c)| f == folder_id && pairs.iter().any(|(_, copy)| *copy == c.path))
            .map(|(_, c)| c.clone());
        output::KeepBothView {
            folder_id: folder_id.to_string(),
            on: rule_keeps_both(rule.as_ref(), record.as_ref()),
            pairs,
            compare,
        }
    }

    /// Turn the folder's keep-both rule on or off — the person's act (F-13).
    fn set_keep_both(&self, peers: &Peers, value: &str) {
        let Some((on, folder_id)) = value.split_once('|') else { return };
        let rule = match on {
            "on" => crate::domain::files::person_files::MergeRule::keep_both(),
            "off" => crate::domain::files::person_files::MergeRule::choose(),
            _ => return,
        };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            // A refused write is the notice; the toggle redraws from the tree.
            let (notice, flag, id, dispatch) = (self.notice.clone(), self.watch.flag(), folder_id.to_string(), _dispatch.clone());
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(why) = crate::domain::files::person_files::set_merge_rule(&dispatch, &id, rule).await {
                    *notice.borrow_mut() = Some(FilesNotice::Error(why));
                }
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (rule, folder_id);
    }

    /// Keep one file of a keep-both pair.
    fn keep_copy(&self, peers: &Peers, value: &str) {
        let mut parts = value.splitn(3, '|');
        let (Some(which), Some(folder_id), Some(copy)) = (parts.next(), parts.next(), parts.next()) else { return };
        let keep_copy = match which {
            "original" => false,
            "copy" => true,
            _ => return,
        };
        let Some(original) = crate::domain::files::person_files::keep_both_original(copy) else { return };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        *self.compare.borrow_mut() = None;
        #[cfg(target_arch = "wasm32")]
        {
            let (saying, id, copy, dispatch) = (self.saying(peers), folder_id.to_string(), copy.to_string(), _dispatch.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let said = match crate::domain::files::folder_sync::keep_one_copy(&dispatch, &id, &original, &copy, keep_copy).await {
                    Ok(()) => FilesNotice::Info(crate::i18n::t("files.keep_both_settled", &[("name", &original)])),
                    Err(why) => FilesNotice::Error(crate::i18n::t("files.conflict_failed", &[("name", &original), ("why", &why)])),
                };
                saying.say(said);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (keep_copy, original, folder_id);
    }

    /// Compare a keep-both pair, or close the comparison (`value` = `""`).
    fn compare_copy(&self, peers: &Peers, value: &str) {
        let Some((folder_id, copy)) = value.split_once('|') else {
            *self.compare.borrow_mut() = None;
            return;
        };
        let Some(original) = crate::domain::files::person_files::keep_both_original(copy) else { return };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        let view = |load| output::CompareView { path: copy.to_string(), load };
        *self.compare.borrow_mut() = Some((folder_id.to_string(), view(output::CompareLoad::Loading)));
        #[cfg(target_arch = "wasm32")]
        {
            let (slot, flag, id, copy) = (self.compare.clone(), self.watch.flag(), folder_id.to_string(), copy.to_string());
            wasm_bindgen_futures::spawn_local(async move {
                let load = match crate::domain::files::folder_sync::compare_copies(&_dispatch, &id, &original, &copy).await {
                    Ok(c) => output::CompareLoad::Ready(c),
                    Err(why) => output::CompareLoad::Failed(why),
                };
                let mut slot = slot.borrow_mut();
                if matches!(slot.as_ref(), Some((f, c)) if *f == id && c.path == copy) {
                    *slot = Some((id, output::CompareView { path: copy, load }));
                }
                drop(slot);
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (original, view);
    }

    /// ⭐⭐ **Who can see this folder** — read from the share set, which is the
    /// only record of it (`B-9`: privacy is a grant).
    fn folder_sharing(
        &self,
        peers: &Peers,
        folder_id: &str,
        labels: &[(String, String)],
    ) -> output::FolderSharing {
        let label = labels
            .iter()
            .find(|(id, _)| id == folder_id)
            .map(|(_, shown)| shown.clone())
            .unwrap_or_else(|| folder_id.to_string());
        let name = |pid: &str| (pid.to_string(), crate::shell::views::display_name(peers, pid));
        let share = self.folder_share(peers, folder_id);
        let shared_by = crate::domain::files::folder_sync::origin_of(peers, &self.peer_id, folder_id).map(|pid| name(&pid));
        let shared_with: Vec<output::SharedWith> = share
            .as_ref()
            .map(|s| {
                s.grantees()
                    .iter()
                    .filter(|g| shared_by.as_ref().is_none_or(|(by, _)| by != *g))
                    .map(|g| {
                        let (peer, shown) = name(g);
                        output::SharedWith { can_edit: s.versions_for(g), peer, name: shown }
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Everyone this profile has ever connected to who is a person (never
        // this machine's own backend), minus the ones already on the list — by
        // difference, so the two controls cannot offer the same peer.
        let candidates: Vec<(String, String)> = shared::people(peers, &self.peer_id)
            .into_iter()
            .filter(|pid| !shared_with.iter().any(|p| p.peer == *pid) && shared_by.as_ref().is_none_or(|(by, _)| by != pid))
            .map(|pid| name(&pid))
            .collect();
        let chosen = self.share_target.borrow().clone();
        let selected = candidates
            .iter()
            .find(|(pid, _)| *pid == chosen)
            .or_else(|| candidates.first())
            .map(|(pid, _)| pid.clone())
            .unwrap_or_default();
        let invite_edit = self.share_edit.get();
        let confirm = self.share_confirm.borrow().as_ref().and_then(|v| {
            let (verb, pid) = v.split_once('|')?;
            Some((name(pid).1, verb == "add-edit"))
        });
        output::FolderSharing {
            folder_id: folder_id.to_string(),
            label,
            shared_by,
            shared_with,
            candidates,
            selected,
            invite_edit,
            is_root: false,
            within: String::new(),
            files: 0,
            confirm,
        }
    }

    /// This folder's share record, if one has been authored — found by the id
    /// the product itself would give it, so the reader and the writer cannot
    /// disagree about which row is this folder's.
    fn folder_share(&self, peers: &Peers, folder_id: &str) -> Option<crate::domain::share::Share> {
        let want = crate::domain::share::Share::folder(&self.peer_id, folder_id, "", Vec::new(), 0).id();
        crate::domain::share::read_own_shares(peers, &self.peer_id).into_iter().find(|s| s.id() == want)
    }

    /// Which of the person's folders the current `cwd` is inside, if any — the
    /// **first** segment, because that is the one level at which a folder is one
    /// of the person's (`APP-CONVENTION-FILES` F-1; everything deeper is a
    /// directory, and nothing attaches to a directory by identity).
    ///
    /// ⚠ Checked against the folders that actually exist rather than parsed out
    /// of the path: a segment that merely *looks* like an id would otherwise
    /// make a derived folder read as one of the person's.
    /// Which place this window is showing: **the person's choice wins**, else
    /// the computed fallback, settled once (see [`Self::settled`]).
    ///
    /// ⚠ Extracted from [`Self::output`] because a second surface needs the same
    /// answer — [`Self::add_target`], which must not read a `cwd` belonging to
    /// another place. A drop lands in *My files* whichever place is showing, so
    /// without this a `cwd` from `Workspace` that happened to equal a folder id
    /// would place a dropped file into that folder. **Measured: the gate caught
    /// it**, which is why the decision is one function and not two.
    fn showing_place(&self, rows: &[crate::domain::files::file_kinds::FileRow]) -> Place {
        self.chosen.lock().unwrap().chosen.unwrap_or_else(|| {
            self.settled.get().unwrap_or_else(|| {
                let first =
                    Place::ALL.into_iter().find(|p| rows.iter().any(|r| r.place() == *p)).unwrap_or(Place::MyFiles);
                self.settled.set(Some(first));
                first
            })
        })
    }

    /// Which of the person's folders `cwd` is inside, and the path within it.
    ///
    /// A first segment naming one of the folders is that folder; **anything
    /// else is the root folder** (`S-2`), whose contents are shown at the top —
    /// so `""` is the root itself and `trip/day1` is `{root}/trip/day1`. `None`
    /// only when there is no root yet and `cwd` names no folder.
    fn open_folder(&self, cwd: &str, folders: &[(String, String)], root: Option<&str>) -> Option<(String, String)> {
        let (first, rest) = cwd.split_once('/').unwrap_or((cwd, ""));
        if let Some((id, _)) = folders.iter().find(|(id, _)| id == first && Some(id.as_str()) != root) {
            return Some((id.clone(), rest.to_string()));
        }
        root.map(|r| (r.to_string(), cwd.to_string()))
    }

    /// ⭐ `B-131` — the rows to draw, the crumbs, and the state of the controls.
    fn browse(
        &self,
        place: Place,
        rows: &[crate::domain::files::file_kinds::FileRow],
        folder: &crate::domain::files::file_tree::Folder,
        cwd: &str,
        labels: &[(String, String)],
        root: Option<&str>,
    ) -> output::Browse {
        use crate::base::file_types::{group_of, Group};
        let editable = place == Place::MyFiles;
        let search = self.search.borrow().trim().to_string();
        let find = self.find.get();
        let label_of = |id: &str| -> String {
            if Some(id) == root {
                return place_label(place);
            }
            labels.iter().find(|(i, _)| i == id).map(|(_, l)| l.clone()).unwrap_or_else(|| id.to_string())
        };
        let file_item = |row: &crate::domain::files::file_kinds::FileRow, detail: Option<String>| output::Item {
            entry: Some(output::Entry::File(row.file.clone())),
            name: row.name.clone(),
            group: group_of(&row.name),
            // A folder's total counts the bytes known; a row says when its own are not.
            size: row.size.unwrap_or(0),
            count: None,
            when_ms: row.when_ms,
            detail,
            open_path: None,
            row: Some(row.clone()),
            apps: 0,
            link: None,
            conflict: false,
        };
        let owner_detail = |row: &crate::domain::files::file_kinds::FileRow| -> Option<String> {
            let mut parts = Vec::new();
            if !row.owner.is_empty() {
                parts.push(row.owner.clone());
            }
            if matches!(row.file, FileRef::Backup { .. }) {
                parts.push(crate::i18n::t("files.backup", &[]));
            }
            (!parts.is_empty()).then(|| parts.join(" · ")) // i18n-ignore — separator between localized parts
        };
        let items: Vec<output::Item> = if !search.is_empty() || find.is_some() {
            let needle = search.to_lowercase();
            let mut found: Vec<output::Item> = rows
                .iter()
                .filter(|r| needle.is_empty() || r.name.to_lowercase().contains(&needle))
                .filter(|r| find.is_none_or(|f| f.admits(group_of(&r.name))))
                .map(|r| {
                    let where_ = match &r.file {
                        FileRef::InFolder { folder, rel } => {
                            let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                            let base = label_of(folder);
                            if dir.is_empty() { base } else { format!("{base}/{dir}") } // i18n-ignore — a path
                        }
                        FileRef::Work { path, .. } => {
                            path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()
                        }
                        _ => String::new(),
                    };
                    let detail = if where_.is_empty() {
                        owner_detail(r)
                    } else {
                        Some(crate::i18n::t("files.found_in", &[("where", &where_)]))
                    };
                    let mut item = file_item(r, detail);
                    item.name = r.name.rsplit('/').next().unwrap_or(&r.name).to_string();
                    item.group = group_of(&item.name);
                    item
                })
                .collect();
            found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            found
        } else {
            let mut out: Vec<output::Item> = folder
                .folders
                .iter()
                .map(|f| output::Item {
                    entry: if editable { self.entry_for_path(&f.path, labels, root) } else { None },
                    name: f.shown().to_string(),
                    group: Group::Folder,
                    size: f.total_size(),
                    count: Some(f.file_count()),
                    when_ms: None,
                    detail: None,
                    open_path: Some(f.path.clone()),
                    row: None,
                    apps: 0,
                    link: None,
                    conflict: false,
                })
                .collect();
            out.extend(folder.files.iter().map(|r| file_item(r, owner_detail(r))));
            out
        };
        let mut crumbs = vec![(String::new(), place_label(place))];
        let mut walked = String::new();
        for segment in cwd.split('/').filter(|s| !s.is_empty()) {
            if !walked.is_empty() {
                walked.push('/');
            }
            walked.push_str(segment);
            let shown = labels.iter().find(|(id, _)| id == segment).map(|(_, l)| l.clone()).unwrap_or_else(|| segment.to_string());
            crumbs.push((walked.clone(), shown));
        }
        let moving = self.moving.borrow().clone().map(|e| {
            let name = match &e {
                output::Entry::Folder { id } => label_of(id),
                output::Entry::Dir { rel, .. } => rel.rsplit('/').next().unwrap_or(rel).to_string(),
                output::Entry::File(f) => match f {
                    FileRef::InFolder { rel, .. } => rel.rsplit('/').next().unwrap_or(rel).to_string(),
                    _ => String::new(),
                },
            };
            (e, name)
        });
        let can_drop_here = editable
            && moving.as_ref().is_some_and(|(e, _)| {
                let Some((from, rel)) = e.in_folder() else { return false };
                let Some((to, within)) = self.open_folder(cwd, labels, root) else { return false };
                let parent = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                // Not where it already is, and never into itself.
                from != to || (parent != within && within != rel && !within.starts_with(&format!("{rel}/")))
            });
        output::Browse {
            items,
            crumbs,
            editable,
            search,
            find,
            form: self.form.borrow().clone(),
            open_with: None,
            access: Vec::new(),
            moving,
            can_drop_here,
            upload: Some(self.upload.progress()).filter(|p| p.running),
        }
    }

    /// ⭐ **Who can open `name`** (HOST-FILES §8) — every app whose release
    /// declares the file's ending, the remembered one first.
    ///
    /// ⚠ **`x-opens` lives only on a release**, and a visitor holds a foreign
    /// publisher's releases only once something fetched them. So this asks for
    /// the ones it lacks — once per session each, through the Apps window's own
    /// fetch — and says how many it is still waiting on rather than showing a
    /// list that silently omits them.
    fn open_with_choices(&self, peers: &Peers, name: &str) -> output::OpenWith {
        use crate::domain::apps::launcher::AppPin;
        let ext = crate::domain::apps::app_fs::ext_of(name);
        let launcher = crate::shell::views::games::resolve_launcher(peers, &self.peer_id);
        let remembered = peers
            .get_entity(&self.peer_id, &crate::domain::apps::app_fs::remembered_path(&self.peer_id))
            .map(|e| crate::domain::apps::app_fs::remembered_from_entity(&e))
            .unwrap_or_default();
        let mut known = Vec::new();
        let mut pending = 0;
        for app in &launcher.apps {
            let AppPin::Release(hash) = app.pin else { continue };
            let entry = crate::domain::apps::catalog::CatalogEntry {
                id: app.id.clone(),
                release: hash,
                name: None,
                glyph: None,
                category: None,
                description: None,
                tags: Vec::new(),
            };
            match crate::domain::apps::view::read_app(&peers.folder_peer(&self.peer_id), &app.publisher, &entry) {
                Ok(v) => known.push((app, v.release.requests.opens.clone(), v.release.requests.folder_pick.is_some())),
                Err(crate::domain::apps::view::ViewError::ReleaseMissing(_))
                    if app.origin.is_some() && !self.releases_failed.borrow().contains(&release_key(app, &hash)) =>
                {
                    pending += 1;
                    self.ask_release(peers, app, hash);
                }
                Err(_) => {}
            }
        }
        let openers: Vec<crate::domain::apps::app_fs::Opener<'_>> = known
            .iter()
            .map(|(a, opens, takes_files)| crate::domain::apps::app_fs::Opener {
                selection: a.selection_key(),
                name: a.name.clone(),
                opens,
                takes_files: *takes_files,
            })
            .collect();
        let candidates = ext
            .as_deref()
            .map(|x| crate::domain::apps::app_fs::candidates(x, &openers, remembered.get(x).map(String::as_str)))
            .unwrap_or_default();
        let others = crate::domain::apps::app_fs::others(&openers, &candidates);
        let to_choices = |list: Vec<crate::domain::apps::app_fs::Candidate>| -> Vec<output::OpenChoice> {
            list.into_iter()
                .filter_map(|c| {
                    let app = launcher.find(&c.selection)?;
                    let AppPin::Release(hash) = app.pin else { return None };
                    let release = crate::domain::apps::foreign::ReleaseRef { publisher: app.publisher.clone(), id: app.id.clone(), hash };
                    let launch = (!app_running(&app.state_key()))
                        .then(|| crate::base::entity_ref::EntityRef::live(&app.publisher, format!("/{}", release.tree_key())));
                    Some(output::OpenChoice { selection: c.selection, name: c.name, edit: c.edit, launch })
                })
                .collect()
        };
        output::OpenWith { ext, choices: to_choices(candidates), others: to_choices(others), pending }
    }

    /// Fetch one release *Open with* needs, once per window.
    #[cfg(target_arch = "wasm32")]
    fn ask_release(&self, peers: &Peers, app: &crate::domain::apps::launcher::LauncherApp, hash: entity_hash::Hash) {
        let Some(origin) = app.origin.clone() else { return };
        let key = release_key(app, &hash);
        if !self.releases_asked.borrow_mut().insert(key.clone()) {
            return;
        }
        let Some(writer) = peers.dispatch_handle(&self.peer_id) else { return };
        let rref = crate::domain::apps::foreign::ReleaseRef { publisher: app.publisher.clone(), id: app.id.clone(), hash };
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        let failed = self.releases_failed.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if !crate::shell::views::games::fetch_release(&writer, &origin, &rref, Some(window_id)).await {
                failed.borrow_mut().insert(key);
            }
            dirty.mark();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ask_release(&self, _peers: &Peers, _app: &crate::domain::apps::launcher::LauncherApp, _hash: entity_hash::Hash) {}

    /// ⭐ **Open with, the host's half** (§8): the person's choice IS the pick.
    /// Grant the file as an open pick would (write for `edit`, read for
    /// `view`, the same handle again for the same file), leave the app an open
    /// request for its host to take, and remember the choice for this ending.
    /// Launching the app is the DOM's half — the same press also carries the
    /// [`output::OpenChoice::launch`] action, or nothing when it is running.
    fn open_with(&self, peers: &Peers, selection: &str) {
        if let Err(why) = self.try_open_with(peers, selection) {
            // A refusal only a log shows is a silence (desktop-tauri's rule).
            tracing::warn!(%selection, %why, "files: open with refused");
            self.say(FilesNotice::Error(why));
        }
    }

    /// ⭐ **Take an app's permission back** (`B-128` item 2, HOST-FILES §3):
    /// the grant record goes, at once. A running app's next call with the
    /// handle is refused `not-granted`, and its watch is told so and dropped
    /// (`app_fs::regrant`). Only a grant the open form lists is removed.
    fn take_back(&self, peers: &Peers, key: &str) {
        let Some(output::Form::AppAccess { entry, name }) = self.form.borrow().clone() else { return };
        let Some((app_key, handle)) = key.split_once('|') else { return };
        let Some((folder, at)) = entry.granted_at() else { return };
        let Some(fs) = self.fs(peers) else {
            return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
        };
        let grants = crate::domain::apps::app_fs::all_grants(&fs, &self.peer_id);
        if !crate::domain::apps::app_fs::grants_at(&grants, folder, at).any(|(k, g)| k == app_key && g.handle == handle) {
            return;
        }
        crate::domain::apps::app_fs::FsTree::remove_detached(&fs, crate::domain::apps::app_fs::grant_path(&self.peer_id, app_key, handle));
        tracing::info!(app = %app_key, "files: an app's permission taken back");
        self.say(FilesNotice::Info(crate::i18n::t("files.access_removed", &[("name", &name)])));
        self.watch.mark_dirty();
    }

    fn try_open_with(&self, peers: &Peers, selection: &str) -> Result<(), String> {
        let Some(output::Form::OpenWith { entry, name }) = self.form.borrow().clone() else {
            return Err("the Open with list was closed".into()); // i18n-ignore — a log detail
        };
        let (folder, rel) = entry.in_folder().ok_or("not a file in one of your folders")?; // i18n-ignore
        let choices = self.open_with_choices(peers, &name);
        let choice = choices
            .choices
            .iter()
            .chain(&choices.others)
            .find(|c| c.selection == selection)
            .ok_or("that app no longer opens this file")?; // i18n-ignore
        let launcher = crate::shell::views::games::resolve_launcher(peers, &self.peer_id);
        let app = launcher.find(selection).ok_or("that app is not installed here")?; // i18n-ignore
        let writer = peers.dispatch_handle(&self.peer_id).ok_or("this profile cannot write")?; // i18n-ignore
        let app_key = app.state_key();
        let me = &self.peer_id;
        let prefix = crate::domain::apps::app_fs::grants_prefix(me, &app_key);
        let grants: Vec<crate::domain::apps::app_fs::Grant> = crate::domain::apps::workspace::WorkStore::list(&writer, &prefix)
            .into_iter()
            .filter_map(|p| crate::domain::apps::workspace::WorkStore::get(&writer, &p))
            .filter_map(|e| crate::domain::apps::app_fs::Grant::from_entity(&e).ok())
            .collect();
        let mode = if choice.edit { crate::domain::apps::app_fs::Mode::Write } else { crate::domain::apps::app_fs::Mode::Read };
        let grant = crate::domain::apps::app_fs::grant_for(&grants, folder, rel, crate::domain::apps::app_fs::Kind::File, mode, crate::domain::share::now_epoch_ms());
        writer.put_detached(crate::domain::apps::app_fs::grant_path(me, &app_key, &grant.handle), grant.to_entity()?);
        writer.put_detached(crate::domain::apps::app_fs::open_request_path(me, &app_key), crate::domain::apps::app_fs::open_request_entity(&grant.handle)?);
        // Remembered only from the declared list: a press under *Other apps* is
        // one try, not "the app for this ending" — it would put an app that never
        // said it reads `.ext` first in every later list.
        if let Some(ext) = choices.ext.as_ref().filter(|_| choices.choices.iter().any(|c| c.selection == selection)) {
            crate::domain::apps::app_fs::remember_opener(peers, me, ext, selection);
        }
        tracing::info!(app = %app_key, mode = mode.as_str(), "files: open with");
        *self.form.borrow_mut() = None;
        Ok(())
    }

    /// What a person calls `entry` — for the form that asks about it.
    fn entry_name(&self, peers: &Peers, entry: &output::Entry) -> String {
        match entry {
            output::Entry::Folder { id } => {
                crate::domain::files::person_files::display_labels(&crate::domain::files::person_files::list_folders(peers, &self.peer_id))
                    .into_iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, l)| l)
                    .unwrap_or_else(|| id.clone())
            }
            output::Entry::Dir { rel, .. } | output::Entry::File(FileRef::InFolder { rel, .. }) => {
                rel.rsplit('/').next().unwrap_or(rel).to_string()
            }
            output::Entry::File(f) => file_kinds::list(peers, &self.peer_id)
                .into_iter()
                .find(|r| &r.file == f)
                .map(|r| r.name)
                .unwrap_or_default(),
        }
    }

    /// The [`output::Entry`] a folder row in *My files* is, from its path.
    fn entry_for_path(&self, path: &str, labels: &[(String, String)], root: Option<&str>) -> Option<output::Entry> {
        let (id, rest) = self.open_folder(path, labels, root)?;
        if rest.is_empty() {
            (Some(id.as_str()) != root).then_some(output::Entry::Folder { id })
        } else {
            Some(output::Entry::Dir { folder: id, rel: rest })
        }
    }

    /// Is the window at the top of the Files Hub itself — where a share is
    /// of everything at the top?
    fn at_root_top(&self, peers: &Peers) -> bool {
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        matches!(self.here(peers), Some((id, within)) if Some(&id) == root.as_ref() && within.trim_matches('/').is_empty())
    }

    /// The person's folder and the path inside it that the window is showing.
    fn here(&self, peers: &Peers) -> Option<(String, String)> {
        let labels = crate::domain::files::person_files::display_labels(&crate::domain::files::person_files::list_folders(peers, &self.peer_id));
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        self.open_folder(&self.cwd.borrow(), &labels, root.as_deref())
    }

    fn fs<'a>(&'a self, peers: &'a Peers) -> Option<PeersFs<'a>> {
        let writer = peers.dispatch_handle(&self.peer_id)?;
        Some(PeersFs { peers, peer_id: &self.peer_id, writer })
    }

    /// ⭐ *New folder*, wherever the person is: at the top of *My files* it is
    /// one of their folders (F-1, shareable on its own); inside one, a directory.
    fn make_folder(&self, peers: &Peers, name: &str) {
        let name = match crate::domain::files::person_files::normalize_segment(name.trim()) {
            Ok(n) => n,
            Err(why) => return self.say(FilesNotice::Error(crate::i18n::t("files.bad_name", &[("why", &why)]))),
        };
        let top = self.cwd.borrow().is_empty();
        match (top, self.here(peers)) {
            (false, Some((folder, within))) => {
                let Some(fs) = self.fs(peers) else {
                    return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
                };
                let at = if within.is_empty() { name.clone() } else { format!("{within}/{name}") };
                match crate::domain::apps::app_fs::make_directory(&fs, &self.peer_id, &folder, &at) {
                    Ok(change) => self.apply(peers, &fs, change, crate::i18n::t("files.folder_added", &[("name", &name)]), name),
                    Err(r) => self.say(FilesNotice::Error(reason_text(&r, &name))),
                }
            }
            _ => self.new_folder(peers, &name),
        }
    }

    /// ⭐ Rename what the open form names.
    fn rename(&self, peers: &Peers, new_name: &str) {
        let Some(output::Form::Rename { entry, name: old }) = self.form.borrow().clone() else { return };
        let new_name = match crate::domain::files::person_files::normalize_segment(new_name.trim()) {
            Ok(n) => n,
            Err(why) => return self.say(FilesNotice::Error(crate::i18n::t("files.bad_name", &[("why", &why)]))),
        };
        *self.form.borrow_mut() = None;
        if new_name == old {
            return;
        }
        match &entry {
            output::Entry::Folder { id } => {
                let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
                    return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
                };
                let (id, saying, label) = (id.clone(), self.saying(peers), new_name.clone());
                crate::shell::windowing::act::act(
                    async move { crate::domain::files::person_files::relabel(&dispatch, &id, &label).await },
                    move |done| {
                        saying.say(match done {
                            Ok(()) => FilesNotice::Info(crate::i18n::t("files.renamed", &[("name", &new_name)])),
                            Err(why) => FilesNotice::Error(crate::i18n::t("files.rename_failed", &[("name", &old), ("why", &why)])),
                        })
                    },
                );
            }
            _ => {
                let Some((folder, rel)) = entry.in_folder() else { return };
                let to = match rel.rsplit_once('/') {
                    Some((dir, _)) => format!("{dir}/{new_name}"),
                    None => new_name.clone(),
                };
                let Some(fs) = self.fs(peers) else {
                    return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
                };
                match crate::domain::apps::app_fs::move_entry(&fs, &self.peer_id, folder, rel, folder, &to) {
                    Ok((_, change)) => self.apply(peers, &fs, change, crate::i18n::t("files.renamed", &[("name", &new_name)]), new_name),
                    Err(r) => self.say(FilesNotice::Error(reason_text(&r, &new_name))),
                }
            }
        }
    }

    /// ⭐ Delete — the confirm press. A folder of the person's goes with
    /// everything in it, and stops being shared and kept.
    fn delete(&self, peers: &Peers, entry: &output::Entry) {
        *self.form.borrow_mut() = None;
        match entry {
            output::Entry::Folder { id } => {
                // ⛔ B-161: the guard needs the root read, not a render's `None`.
                match crate::domain::files::person_files::root_folder_id_for_write(peers, &self.peer_id) {
                    Err(()) => return self.say(FilesNotice::Error(crate::i18n::t("state.loading", &[]))),
                    Ok(root) if root.as_deref() == Some(id.as_str()) => return,
                    Ok(_) => {}
                }
                let Some(fs) = self.fs(peers) else {
                    return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
                };
                let label = crate::domain::files::person_files::display_labels(&crate::domain::files::person_files::list_folders(peers, &self.peer_id))
                    .into_iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, l)| l)
                    .unwrap_or_else(|| id.clone());
                // Unbound on purpose, unlike `remove_entry` (`B-198`): the person
                // deleted the folder and everything in it, which covers a file
                // that landed in it a moment ago.
                use crate::domain::apps::app_fs::FsTree;
                for p in fs.list(&crate::domain::files::person_files::folder_prefix(&self.peer_id, id)) {
                    fs.remove_detached(p);
                }
                if let Some(share) = self.folder_share(peers, id) {
                    crate::domain::share::withdraw_share(&fs.writer, &self.peer_id, &share.id());
                }
                // A deleted folder is pulled from nobody: its member records go
                // with it (the share above was its other half).
                for remote in crate::domain::files::folder_sync::members_of(peers, &self.peer_id, id) {
                    DispatchExt::remove_detached(&fs.writer, entity_sdk_files::members::member_path(&self.peer_id, id, &remote));
                }
                self.cwd.borrow_mut().clear();
                self.say_saved(peers, crate::i18n::t("files.deleted", &[("name", &label)]));
            }
            output::Entry::File(file) if entry.in_folder().is_none() => self.remove(peers, file),
            _ => {
                let Some((folder, rel)) = entry.in_folder() else { return };
                let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
                let Some(fs) = self.fs(peers) else {
                    return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
                };
                match crate::domain::apps::app_fs::remove_entry(&fs, &self.peer_id, folder, rel) {
                    Ok(change) => self.apply(peers, &fs, change, crate::i18n::t("files.deleted", &[("name", &name)]), name),
                    Err(r) => self.say(FilesNotice::Error(reason_text(&r, &name))),
                }
            }
        }
    }

    /// ⭐ Put what was picked up down in the folder being shown.
    /// ⭐ **A directory at the Files Hub's top becomes a folder of its own**
    /// (`B-232` item 8) — one made before *Upload folder* did this itself (the
    /// operator's *Pictures*), so it can be shared on its own. The folder is
    /// made and labelled with the directory's name, then everything under the
    /// directory moves to its top in one change (`app_fs::lift_directory`).
    ///
    /// ⚠ What the Hub's share covered, the new folder does not: it is shared
    /// with nobody until the person shares it, and the notice says so.
    fn lift_dir(&self, peers: &Peers, value: &str) {
        let Some(output::Entry::Dir { folder, rel }) = output::Entry::decode(value) else { return };
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        if root.as_deref() != Some(folder.as_str()) || rel.contains('/') {
            return; // only a directory at the Hub's own top; a hand-made event is ignored
        }
        let (Some(dispatch), Some(writer)) = (peers.dispatch_handle(&self.peer_id), peers.dispatch_handle(&self.peer_id)) else {
            return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
        };
        // ⭐ A folder already called that takes it, as an upload's does
        // (`add_target`): a second press, or a *Pictures* made since, is not a
        // twin. A file of the same name there refuses the whole move.
        let existing = crate::domain::files::person_files::list_folders(peers, &self.peer_id)
            .into_iter()
            .find(|f| f.label.as_deref() == Some(rel.as_str()) && Some(&f.id) != root.as_ref())
            .map(|f| f.id);
        let saying = self.saying(peers);
        let me = self.peer_id.clone();
        crate::adapters::entity::dispatch_ext::run_local(async move {
            use crate::domain::apps::app_fs::FsTree;
            let to = match existing {
                Some(id) => id,
                None => match crate::domain::files::person_files::create_folder(&dispatch, &rel).await {
                    Ok(made) => made.id,
                    Err(why) => return saying.say(FilesNotice::Error(crate::i18n::t("files.lift_failed", &[("name", &rel), ("why", &why)]))),
                },
            };
            // The plan reads the mirror, which may not hold a new folder's
            // record the moment its write returns.
            let record = crate::domain::files::person_files::folder_record_path(&me, &to);
            for _ in 0..50 {
                if FsTree::get(&writer, &record).is_some() {
                    break;
                }
                crate::adapters::entity::dispatch_handle::delay_ms(20).await;
            }
            let said = match crate::domain::apps::app_fs::lift_directory(&writer, &me, &folder, &rel, &to) {
                Ok(change) => match crate::domain::apps::app_fs::apply(&writer, change).await {
                    Ok(()) => FilesNotice::Info(crate::i18n::t("files.lifted", &[("name", &rel)])),
                    Err(r) => FilesNotice::Error(reason_text(&r, &rel)),
                },
                Err(r) => FilesNotice::Error(reason_text(&r, &rel)),
            };
            saying.say(said);
        });
    }

    fn move_here(&self, peers: &Peers) {
        let Some(entry) = self.moving.borrow_mut().take() else { return };
        let Some((from, rel)) = entry.in_folder() else { return };
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let Some((to, within)) = self.here(peers) else { return };
        let dest = if within.is_empty() { name.clone() } else { format!("{within}/{name}") };
        let Some(fs) = self.fs(peers) else {
            return self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
        };
        match crate::domain::apps::app_fs::move_entry(&fs, &self.peer_id, from, rel, &to, &dest) {
            Ok((_, change)) => self.apply(peers, &fs, change, crate::i18n::t("files.moved", &[("name", &name)]), name),
            Err(r) => self.say(FilesNotice::Error(reason_text(&r, &name))),
        }
    }

    fn remove(&self, peers: &Peers, file: &FileRef) {
        let Some(writer) = peers.dispatch_handle(&self.peer_id) else { return };
        match file {
            // The manifest goes; the bytes stay in this device's content store,
            // unlisted, until storage reclaim exists (buildout item 21) — the
            // notice says so rather than promising a delete.
            FileRef::Kept { set, app, blob_hex } => {
                writer.remove_detached(app_paths_kept(&self.peer_id, set, app, blob_hex));
                self.say_saved(peers, crate::i18n::t("files.removed_kept", &[]));
            }
            FileRef::Mine { blob_hex } => {
                writer.remove_detached(crate::app_paths::user_file_path(crate::app_paths::APP_ID, &self.peer_id, blob_hex));
                self.say_saved(peers, crate::i18n::t("files.removed_kept", &[]));
            }
            // ⚠ **Unbind, not delete** — the same promise the arms above make,
            // for the same reason: the bytes stay in this device's content
            // store, unlisted, until storage reclaim exists. The convention is
            // explicit that *delete*, for a person's data, means unbind.
            FileRef::InFolder { folder, rel } => {
                writer.remove_detached(crate::domain::files::person_files::file_path(&self.peer_id, folder, rel));
                self.say_saved(peers, crate::i18n::t("files.removed_kept", &[]));
            }
            FileRef::Backup { key, stamp } => {
                crate::domain::apps::saves::drop_backup(peers, &writer, &self.peer_id, key, *stamp);
                self.say_saved(peers, crate::i18n::t("saves.backup_dropped", &[]));
            }
            // Refused by `FileRef::actions`; a hand-made event is ignored.
            FileRef::Save { .. } | FileRef::Work { .. } | FileRef::Offer { .. } => {}
        }
    }

    /// Download a save or a backup as the bundle a `.entitysave` file holds.
    /// Read with an await (`saves::bundle_at`: a large save is on disk), so the
    /// notice lands when it is done.
    fn download_save(&self, peers: &Peers, file: &FileRef, value: &str) {
        let (key, stamp) = match file {
            FileRef::Save { key } => (key.clone(), None),
            FileRef::Backup { key, stamp } => (key.clone(), Some(*stamp)),
            _ => return,
        };
        let Some(writer) = peers.dispatch_handle(&self.peer_id) else { return };
        let name = crate::shell::views::games::state_key_name(peers, &self.peer_id, &key);
        let me = self.peer_id.clone();
        let value = value.to_string();
        let notice = self.notice.clone();
        let flag = self.watch.flag();
        crate::adapters::entity::dispatch_ext::run_local(async move {
            let said = match crate::domain::apps::saves::bundle_at(&writer, &me, &key, stamp, &name, now_ms()).await {
                Ok(Some(bundle)) => {
                    let file = bundle.file_name();
                    match save_file_bytes(&file, &bundle.to_bytes()) {
                        Ok(()) => FilesNotice::Info(crate::i18n::t("files.downloaded", &[("name", &file)])),
                        Err(why) => FilesNotice::Error(crate::i18n::t(
                            "filetransfer.save_failed",
                            &[("name", &file), ("why", &why)],
                        )),
                    }
                }
                Ok(None) => FilesNotice::Error(crate::i18n::t("saves.err_no_save", &[("app", &value)])),
                Err(_) => FilesNotice::Error(crate::i18n::t("saves.err_unreadable", &[("app", &value)])),
            };
            *notice.borrow_mut() = Some(said);
            flag.mark();
        });
    }

    fn import(&self, peers: &Peers) {
        let Some((name, bytes)) = self.inbox.borrow_mut().take() else { return };
        let Some(writer) = peers.dispatch_handle(&self.peer_id) else { return };
        let me = self.peer_id.clone();
        let outcome = crate::domain::apps::saves::import_file(
            peers,
            &writer,
            &self.peer_id,
            &name,
            &bytes,
            |id| crate::shell::views::games::publishers_of_id(peers, &me, id),
            now_ms(),
            {
                let (written, slot) = (peers.written_so_far(&self.peer_id), self.notice_slot());
                move |o: crate::domain::apps::saves::FileImport| {
                    // A refusal wrote nothing: an error now, not a save to wait on.
                    if o.is_error() {
                        crate::shell::monitor::save_ack::NoticeSlot::show(&slot, o.message(), true);
                    } else {
                        crate::shell::monitor::save_ack::acknowledge(written.again(), o.message(), slot)
                    }
                }
            },
        );
        if outcome.is_error() {
            self.say(FilesNotice::Error(outcome.message()));
        }
    }

    /// Every file in `place`, as the archive will hold it. Sync: the bytes that
    /// need a round trip are named, not fetched ([`ExportSource::Stored`]).
    #[cfg(test)]
    pub fn export_plan(&self, peers: &Peers, place: Place) -> ExportPlan {
        self.export_plan_sized(peers, place).into_iter().map(|(item, _)| item).collect()
    }

    /// [`Self::export_plan`] with each file's size — off its row (a record's
    /// `size`, a save's header), **never by reading a body**, so an export can be
    /// refused before it holds anything (`B-153` H7).
    fn export_plan_sized(&self, peers: &Peers, place: Place) -> Vec<((String, u64, ExportSource), u64)> {
        let stored = |namespace: &'static str, hex: &str| match crate::domain::files::file_offer::hash_from_id(hex) {
            Ok(blob) => ExportSource::Stored { namespace, blob },
            Err(e) => ExportSource::Unreadable(e),
        };
        let writer = peers.dispatch_handle(&self.peer_id);
        file_kinds::list(peers, &self.peer_id)
            .into_iter()
            .filter(|r| r.place() == place)
            .map(|row| {
                let secs = row.when_ms.map(|ms| ms / 1000).unwrap_or(0);
                let item = match &row.file {
                    FileRef::Mine { blob_hex } => (row.name.clone(), secs, stored(crate::domain::files::user_files::NAMESPACE, blob_hex)),
                    // ⭐ `B-106`: under the folder, by the path it is bound at —
                    // which is what makes an export of *My files* hold the
                    // person's directory structure instead of flattening it.
                    // The blob pointer rides the row (F-2 keys the file by name).
                    FileRef::InFolder { folder, rel } => (
                        rel.clone(),
                        secs,
                        match &row.blob_hex {
                            Some(hex) => match crate::domain::files::file_offer::hash_from_id(hex) {
                                Ok(blob) => ExportSource::InFolder { folder: folder.clone(), blob },
                                Err(e) => ExportSource::Unreadable(e),
                            },
                            // An export diagnostic: it reaches the
                            // `tracing::warn` and the left-out COUNT, which is
                            // what a person actually reads — as `"gone"` below.
                            None => ExportSource::Unreadable("no content pointer on the row".into()), // i18n-ignore — an export log diagnostic, not a person's sentence
                        },
                    ),
                    // Under the app's name: two apps may each keep a `notes.txt`.
                    FileRef::Kept { blob_hex, .. } => {
                        (format!("{}/{}", row.owner, row.name), secs, stored(crate::domain::files::kept_files::NAMESPACE, blob_hex))
                    }
                    FileRef::Offer { blob_hex } => (row.name.clone(), secs, stored(crate::domain::files::file_offer::NAMESPACE, blob_hex)),
                    // Under the KEY, not the id: two publishers' `calc` must not
                    // overwrite each other inside one archive (R1).
                    FileRef::Save { key } => {
                        let path = crate::app_paths::app_save_path(crate::app_paths::APP_ID, &self.peer_id, key);
                        (format!("{key}.json"), secs, ExportSource::Save { path })
                    }
                    FileRef::Backup { key, stamp } => {
                        let path = crate::app_paths::app_backup_path(crate::app_paths::APP_ID, &self.peer_id, key, *stamp);
                        (format!("backups/{key}-{stamp}.json"), secs, ExportSource::Save { path })
                    }
                    FileRef::Work { key, path } => {
                        let source = match &writer {
                            Some(_) => ExportSource::Work {
                                prefix: crate::app_paths::app_workspace_prefix(crate::app_paths::APP_ID, &self.peer_id, key),
                                path: path.clone(),
                            },
                            None => ExportSource::Unreadable(crate::domain::files::file_offer::not_routed_message(&self.peer_id)),
                        };
                        (format!("{key}/{path}"), secs, source)
                    }
                };
                // `None` = its blob is not here (a held one gives `read_folder` its
                // size), so the file cannot be read into the archive either.
                (item, row.size.unwrap_or(0))
            })
            .collect()
    }

    /// Download every file in `place` as one archive: a `.zip` (members stored
    /// where the engine cannot deflate), or a `.tar.gz` (a plain `.tar` on an
    /// engine without gzip). Files that cannot be read are left out and counted
    /// in the notice — never a silently short archive.
    /// The archive plan for one folder of `place`: every file under `path`,
    /// named by its path inside that folder.
    #[cfg(test)]
    pub fn export_folder_plan(&self, peers: &Peers, place: Place, path: &str) -> ExportPlan {
        self.export_folder_plan_sized(peers, place, path).into_iter().map(|(item, _)| item).collect()
    }

    fn export_folder_plan_sized(&self, peers: &Peers, place: Place, path: &str) -> Vec<((String, u64, ExportSource), u64)> {
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        let rows: Vec<crate::domain::files::file_kinds::FileRow> =
            file_kinds::list(peers, &self.peer_id).into_iter().filter(|r| r.place() == place).collect();
        let prefix = format!("{}/", path.trim_matches('/'));
        rows.iter()
            .zip(self.export_plan_sized(peers, place))
            .filter_map(|(row, ((_, secs, source), size))| {
                // The path a person sees: the root folder's files sit at the top.
                let full = crate::domain::files::file_tree::path_of(row);
                let shown = match (&row.file, root.as_deref()) {
                    (FileRef::InFolder { folder, rel }, Some(r)) if folder == r => rel.clone(),
                    _ => full,
                };
                shown.strip_prefix(&prefix).map(|inside| ((inside.to_string(), secs, source), size))
            })
            .collect()
    }

    fn export_archive(&self, peers: &Peers, place: Place, format: ArchiveFormat) {
        self.export_with(peers, self.export_plan_sized(peers, place), place.key().to_string(), format)
    }

    fn export_folder(&self, peers: &Peers, path: &str) {
        let place = self.showing_place(&file_kinds::list(peers, &self.peer_id));
        let labels = crate::domain::files::person_files::display_labels(&crate::domain::files::person_files::list_folders(peers, &self.peer_id));
        let last = path.rsplit('/').next().unwrap_or(path);
        let stem = labels.iter().find(|(id, _)| id == last).map(|(_, l)| l.clone()).unwrap_or_else(|| last.to_string());
        let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' }).collect();
        self.export_with(peers, self.export_folder_plan_sized(peers, place, path), stem, ArchiveFormat::Zip)
    }

    /// ⛔ **Refuse an export this tab cannot hold, before reading a file of it**
    /// (`B-153` H7). Until the archive streams, it holds every file, their
    /// deflated copies and the archive at once; running out of memory is an
    /// abort, not an error the export can report. The total comes off the rows'
    /// sizes ([`Self::export_plan_sized`]), never off the bodies. `None`: it
    /// fits, or there is nothing to export.
    fn export_refusal(sized: &[((String, u64, ExportSource), u64)], growable: u64) -> Option<String> {
        let total = sized.iter().map(|(_, n)| *n).fold(0u64, u64::saturating_add);
        upload::no_room_to_export(total, growable)
    }

    fn export_with(&self, peers: &Peers, sized: Vec<((String, u64, ExportSource), u64)>, stem: String, format: ArchiveFormat) {
        if sized.is_empty() {
            self.say(FilesNotice::Info(crate::i18n::t("files.empty", &[])));
            return;
        }
        if let Some(why) = Self::export_refusal(&sized, upload::growable_bytes()) {
            self.say(FilesNotice::Error(why));
            return;
        }
        let plan: ExportPlan = sized.into_iter().map(|(item, _)| item).collect();
        #[cfg(target_arch = "wasm32")]
        {
            let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
                self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
                return;
            };
            let writer = peers.dispatch_handle(&self.peer_id);
            let self_peer = self.peer_id.clone();
            let notice = self.notice.clone();
            let flag = self.watch.flag();
            let stem = format!("{stem}-{}", date_stamp());
            *notice.borrow_mut() = Some(FilesNotice::Info(crate::i18n::t("files.exporting", &[("n", &plan.len().to_string())])));
            flag.mark();
            wasm_bindgen_futures::spawn_local(async move {
                let mut entries = Vec::new();
                let mut unread = 0usize;
                for (path, mtime, source) in plan {
                    let bytes = match source {
                        ExportSource::Stored { namespace, blob } => crate::domain::files::file_offer::read_own_in(&dispatch, namespace, &blob).await,
                        ExportSource::InFolder { folder, blob } => crate::domain::files::person_files::read_blob(&dispatch, &folder, &blob).await,
                        ExportSource::Work { prefix, path } => match &writer {
                            Some(w) => crate::domain::apps::workspace::read_loaded(w, &prefix, &path).await.map_err(|why| why.to_string()),
                            None => Err(crate::domain::files::file_offer::not_routed_message(&self_peer)),
                        },
                        ExportSource::Save { path } => match &writer {
                            Some(w) => match w.load_at(&path).await {
                                Ok(Some(e)) => Ok(crate::domain::apps::format::AppSave::from_entity(&e).state.into_bytes()),
                                Ok(None) => Err("gone".to_string()), // i18n-ignore — an export log diagnostic, not a person's sentence
                                Err(e) => Err(format!("could not be read: {e}")), // i18n-ignore — an export log diagnostic
                            },
                            None => Err(crate::domain::files::file_offer::not_routed_message(&self_peer)),
                        },
                        ExportSource::Unreadable(why) => Err(why),
                    };
                    match bytes {
                        Ok(bytes) => entries.push(crate::base::archive::ArchiveEntry { path, bytes, mtime }),
                        Err(why) => {
                            tracing::warn!(path = %path, why = %why, "files export: left out a file that could not be read");
                            unread += 1;
                        }
                    }
                }
                crate::base::archive::unique_names(&mut entries);
                let (name, tar) = match format {
                    ArchiveFormat::Zip => {
                        let mut deflated = Vec::with_capacity(entries.len());
                        for e in &entries {
                            match crate::adapters::entity::ops::gzip::deflate_raw(&e.bytes).await {
                                Ok(d) => deflated.push(Some(d)),
                                Err(err) => {
                                    tracing::warn!(error = ?err, "files export: no deflate here, the zip stores its files");
                                    deflated.push(None);
                                }
                            }
                        }
                        (format!("{stem}.zip"), crate::base::archive::write_zip(&entries, &deflated))
                    }
                    ArchiveFormat::TarGz => {
                        let tar = crate::base::archive::write_tar(&entries);
                        match crate::adapters::entity::ops::gzip::gzip(&tar.bytes).await {
                            Ok(gz) => (format!("{stem}.tar.gz"), crate::base::archive::Archive { bytes: gz, ..tar }),
                            Err(e) => {
                                tracing::warn!(error = ?e, "files export: no gzip here, handing over a plain .tar");
                                (format!("{stem}.tar"), tar)
                            }
                        }
                    }
                };
                let left_out = unread + tar.skipped.len();
                let said = match crate::adapters::entity::ops::download::save_bytes(&name, &tar.bytes) {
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
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (peers, format, stem, plan);
    }

    /// ⭐ Make one of the person's folders — `APP-CONVENTION-FILES` F-1's
    /// **person act**. Mints an id, binds the label record inside the prefix.
    fn new_folder(&self, peers: &Peers, label: &str) {
        let label = label.trim().to_string();
        if label.is_empty() {
            return;
        }
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            let (saying, dispatch) = (self.saying(peers), _dispatch.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let made: Result<crate::domain::files::person_files::FolderCreated, String> =
                    crate::domain::files::person_files::create_folder(&dispatch, &label).await;
                let said = match made {
                    // ⛔⛔ **Two success surfaces, because there are two success
                    // states.** `create_folder` switches the folder's history on
                    // before it writes the label (`B-103` increment 0), and a
                    // refused `revision:config` leaves a **working folder that
                    // keeps no earlier versions.** Reporting both as *made the
                    // folder* is how a feature silently does nothing — `K-19`'s
                    // whole shape — and reporting the second as a failure would
                    // be a lie about a folder that exists.
                    Ok(made) if made.versioning.is_on() => {
                        FilesNotice::Info(crate::i18n::t("files.folder_added", &[("name", &label)]))
                    }
                    Ok(made) => {
                        let why = match &made.versioning {
                            crate::domain::files::person_files::VersioningState::Off(why) => why.clone(),
                            crate::domain::files::person_files::VersioningState::On => String::new(),
                        };
                        FilesNotice::Error(crate::i18n::t(
                            "files.folder_added_no_versioning",
                            &[("name", &label), ("why", &why)],
                        ))
                    }
                    Err(why) => {
                        FilesNotice::Error(crate::i18n::t("files.add_failed", &[("name", &label), ("why", &why)]))
                    }
                };
                saying.say(said);
            });
        }
    }

    /// ⭐⭐ **Share the open folder with a peer, or stop** — `B-9`'s rule as a
    /// product act: the folder is a place, the **grant** is the authority.
    ///
    /// ⛔⛔ **The existing row is read with an AWAITED read, not the synchronous
    /// one, and that is the whole correctness of this function.** One folder has
    /// one share record (its id is derived from the prefix), so adding a person
    /// is a read-modify-write over an audience list — and on the Worker arm a
    /// synchronous read answers from a cache mirror that seeds asynchronously
    /// (`AP41`). A write computed from an unseeded mirror would **silently
    /// un-share the folder with everyone already on the list**, and nothing
    /// would report it: the row would still be there, still look shared, and
    /// name one peer.
    ///
    /// The capability half is not here: publishing dirties the shares prefix and
    /// `share::ShareSync` recomputes the union of every grant, on an add *and*
    /// on a removal — a key whose last share just went gets an **empty** entry,
    /// which is what revocation consists of.
    fn share_folder(&self, peers: &Peers, value: &str) {
        let Some((verb, grantee)) = value.split_once('|') else { return };
        let (verb, grantee) = (verb.to_string(), grantee.to_string());
        if grantee.is_empty() {
            return;
        }
        let cwd = self.cwd.borrow().clone();
        let labels = crate::domain::files::person_files::display_labels(&crate::domain::files::person_files::list_folders(peers, &self.peer_id));
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        // ⛔ Below a folder's top the panel offers no act: a directory is shared
        // only with its whole folder, and a press from there would share that
        // folder while the person looked at one directory of it.
        let Some((folder_id, within)) = self.open_folder(&cwd, &labels, root.as_deref()) else { return };
        if !within.trim_matches('/').is_empty() {
            return;
        }
        let label = labels
            .iter()
            .find(|(id, _)| *id == folder_id)
            .map(|(_, shown)| shown.clone())
            .unwrap_or_else(|| folder_id.clone());
        let Some(writer) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        // The row's own path, computable without reading anything: the id is
        // derived from the target prefix.
        let path = crate::app_paths::share_path(crate::app_paths::APP_ID, &self.peer_id, &folder_share_id(&self.peer_id, &folder_id, &label));
        let existing = peers.get_entity_async(&self.peer_id, &path);
        let (peer_id, slot, written) = (self.peer_id.clone(), self.notice_slot(), peers.written_so_far(&self.peer_id));
        let share_ack = self.share_ack.clone();
        let now = now_ms();
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let existing = existing.await;
            // The mark goes right before the write, after the read: a mark taken
            // at the click spans the await, and a refusal of anybody else's put
            // during it would be told as this share's (audit (i)).
            let written = written.mark();
            let (keys, effect) = folder_share_effect(&verb, &grantee);
            let said = crate::shell::views::files::apply_folder_share(
                &writer, &peer_id, &folder_id, &label, &verb, &grantee, existing, now,
            )
            .await;
            // ⛔ *Shared* once the PERMISSION carries it, and a withdrawal said
            // only as far as the tree shows (`B-176` item 4). The render follows
            // the ack; nothing here waits.
            match said {
                FilesNotice::Info(done) => {
                    *share_ack.borrow_mut() = Some(crate::shell::monitor::save_ack::ShareAck::new(
                        &peer_id,
                        path,
                        keys,
                        effect,
                        false,
                        label,
                        done,
                        written.again(),
                    ));
                    slot.dirty.mark();
                }
                FilesNotice::Error(why) => crate::shell::monitor::save_ack::NoticeSlot::show(&slot, why, true),
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (writer, peer_id, folder_id, label, verb, grantee, existing, now, slot, written, share_ack);
        }
    }

    /// Where a picked file lands: **the person's folder they are looking into**,
    /// and at the top of My files, **the root folder** (`S-2`) — never the
    /// legacy flat store, which is read but no longer written.
    ///
    /// A pure function of where the person is, so it is testable on native
    /// where the dispatch half is not. The path keeps the directories the
    /// person has walked into, so dropping a file while looking at `trip/` puts
    /// it in `trip/`.
    fn add_target(&self, peers: &Peers, name: &str) -> AddTarget {
        // A folder upload names each file by its path inside the folder
        // (`trip/day1/a.jpg`) and that structure is kept; anything that is not
        // a clean relative path falls back to its last segment.
        // A browser's relative path is `/`-separated; a `\` means a full path
        // some engine leaked, which is a name, not a structure.
        let leaf = (!name.contains('\\'))
            .then(|| crate::domain::files::person_files::normalize_relative(name).ok())
            .flatten()
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| crate::domain::files::user_files::clean_name(name));
        // ⛔ The place first: a drop lands in My files whichever place is
        // showing, and a `cwd` from another place is not a folder of the
        // person's however much it looks like one — so it lands at the root.
        let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
        let listed = crate::domain::files::person_files::list_folders(peers, &self.peer_id);
        let at = if self.showing_place(&file_kinds::list(peers, &self.peer_id)) != Place::MyFiles {
            root.clone().map(|r| (r, String::new()))
        } else {
            let labels = crate::domain::files::person_files::display_labels(&listed);
            self.open_folder(&self.cwd.borrow(), &labels, root.as_deref())
        };
        match at {
            // ⭐⭐ A directory picked or dropped at the TOP of the Files Hub is a
            // folder of its own (F-1) — shareable by itself, never one more
            // directory of the root that only shares with the whole hub (the
            // operator's *Pictures*, 11-30). One already called that takes it;
            // so does a directory the root already has, so an older upload is
            // added to rather than shown twice.
            Some((folder, within)) if Some(&folder) == root.as_ref() && within.trim_matches('/').is_empty() => {
                match leaf.split_once('/') {
                    Some((top, rest)) => {
                        if let Some(f) = listed.iter().find(|f| f.label.as_deref() == Some(top) && Some(&f.id) != root.as_ref()) {
                            return AddTarget::Folder { folder: f.id.clone(), rel: rest.to_string() };
                        }
                        let dir = format!("{}{top}/", crate::domain::files::person_files::folder_prefix(&self.peer_id, &folder));
                        if !peers.tree_listing(&self.peer_id, &dir).is_empty() {
                            return AddTarget::Folder { folder, rel: leaf };
                        }
                        AddTarget::NewFolder { label: top.to_string(), rel: rest.to_string() }
                    }
                    None => AddTarget::Folder { folder, rel: leaf },
                }
            }
            Some((folder, within)) => {
                let within = within.trim_matches('/');
                let rel = if within.is_empty() { leaf } else { format!("{within}/{leaf}") };
                AddTarget::Folder { folder, rel }
            }
            // No root yet, at the top of My files: the root is made on the way,
            // and a directory is its own folder, as above.
            None => match leaf.split_once('/') {
                Some((top, rest)) => match listed.iter().find(|f| f.label.as_deref() == Some(top)) {
                    Some(f) => AddTarget::Folder { folder: f.id.clone(), rel: rest.to_string() },
                    None => AddTarget::NewFolder { label: top.to_string(), rel: rest.to_string() },
                },
                None => AddTarget::NewRoot { rel: leaf },
            },
        }
    }

    /// Queue what was picked or dropped (`B-148`). A big batch is put to the
    /// person first; one arriving while a batch runs joins it.
    fn add(&self, peers: &Peers) {
        let queued: Vec<upload::Pending> = self.adds.borrow_mut().drain(..).collect();
        if queued.is_empty() {
            return;
        }
        if !self.upload.progress().running {
            let files = queued.len() + self.held.borrow().len();
            let bytes: u64 = queued.iter().chain(self.held.borrow().iter()).map(|p| p.size).sum();
            if upload::needs_asking(files, bytes) {
                self.held.borrow_mut().extend(queued);
                *self.form.borrow_mut() = Some(output::Form::ConfirmUpload { files, bytes });
                return;
            }
        }
        self.start_upload(peers, queued);
    }

    /// Resolve where each file lands, NOW (the folder being shown can change
    /// under a long batch), and hand the jobs to the batch.
    fn start_upload(&self, peers: &Peers, pending: Vec<upload::Pending>) {
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            let why = crate::domain::files::file_offer::not_routed_message(&self.peer_id);
            let name = pending.first().map(|p| p.name.clone()).unwrap_or_default();
            self.say(FilesNotice::Error(crate::i18n::t("files.add_failed", &[("name", &name), ("why", &why)])));
            return;
        };
        let jobs: Vec<upload::Job> = pending
            .into_iter()
            .map(|p| {
                // ⭐ `B-106` step 2 — which of the two live sources this lands in.
                // The bound record F-3 decides on is read when the job runs
                // (`upload::run`, `B-184` item 1), never here.
                let dest = match self.add_target(peers, &p.name) {
                    AddTarget::Folder { folder, rel } => upload::Dest::Folder { folder, rel },
                    AddTarget::NewRoot { rel } => upload::Dest::Root { rel },
                    AddTarget::NewFolder { label, rel } => upload::Dest::NewFolder { label, rel },
                };
                upload::Job { pending: p, dest }
            })
            .collect();
        if !self.upload.enqueue(jobs) {
            return; // the running batch takes them
        }
        #[cfg(target_arch = "wasm32")]
        {
            let batch = self.upload.clone();
            let root_label = crate::i18n::t("files.place_hub", &[]);
            // Said against a mark taken before the first file, so *Uploaded N
            // files* waits for the disk.
            let (saying, dispatch) = (self.saying(peers), dispatch.clone());
            let flag = self.watch.flag();
            let tick_flag = flag.clone();
            let gate = self.upload_gate.clone();
            gate.set_open(false);
            let last = Cell::new(0.0_f64);
            wasm_bindgen_futures::spawn_local(async move {
                let done = upload::run(dispatch, batch.clone(), root_label, move || {
                    let now = js_sys::Date::now();
                    if now - last.get() >= UPLOAD_REPAINT_MS {
                        last.set(now);
                        tick_flag.mark();
                    }
                })
                .await;
                let (ok, said) = upload::summary(&done);
                batch.clear_finished();
                saying.say(if ok { FilesNotice::Info(said) } else { FilesNotice::Error(said) });
                gate.set_open(true);
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = dispatch;
    }

    /// ⭐ Show *Shared with me* and ask every known peer what it shares with us.
    /// Each peer is its own load, so one that never answers does not hold the
    /// others' folders back.
    fn refresh_shared(&self, peers: &Peers) {
        let owners = shared::owners_to_ask(peers, &self.peer_id);
        {
            let mut state = self.shared.borrow_mut();
            state.showing = true;
            state.open = None;
            state.owners = owners.iter().map(|o| (o.clone(), shared::Load::Loading)).collect();
        }
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.shared.borrow_mut().owners.clear();
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        #[cfg(target_arch = "wasm32")]
        for owner in owners {
            let (dispatch, me, state, flag) =
                (_dispatch.clone(), self.peer_id.clone(), self.shared.clone(), self.watch.flag());
            // ⭐ `B-104`: a share made after we connected is refused on the
            // handshake's grant; the helper renews once and asks again.
            let renew = peers.renew_peer(&me, &owner);
            wasm_bindgen_futures::spawn_local(async move {
                let found = crate::domain::files::person_files::folders_shared_with_renewing(&dispatch, &owner, &me, renew).await;
                state.borrow_mut().owners.insert(owner, found.into());
                flag.mark();
            });
        }
    }

    /// Open one folder from the list (`"{owner}|{id}"`), or go back (`""`).
    fn open_shared(&self, peers: &Peers, value: &str) {
        if value.is_empty() {
            self.shared.borrow_mut().open = None;
            return;
        }
        let Some(folder) = self.shared.borrow().find(value) else { return };
        self.shared.borrow_mut().open = Some(shared::OpenShared::at(folder, "", 0));
        self.load_shared_level(peers);
    }

    /// Go to one level of the open shared folder (`""` = its top), page one.
    fn shared_dir(&self, peers: &Peers, dir: &str) {
        let dir = dir.trim_matches('/');
        {
            let mut state = self.shared.borrow_mut();
            let Some(open) = state.open.as_mut() else { return };
            *open = shared::OpenShared::at(open.folder.clone(), dir, 0);
        }
        self.load_shared_level(peers);
    }

    /// Another page of the open level.
    fn shared_page(&self, peers: &Peers, value: &str) {
        let Ok(page) = value.parse::<usize>() else { return };
        {
            let mut state = self.shared.borrow_mut();
            let Some(open) = state.open.as_mut() else { return };
            *open = shared::OpenShared::at(open.folder.clone(), &open.dir.clone(), page);
        }
        self.load_shared_level(peers);
    }

    /// Ask the owner for the open level's page — one listing and a record per
    /// file on it ([`crate::domain::files::person_files::read_peer_level`]).
    fn load_shared_level(&self, peers: &Peers) {
        #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
        let Some((folder, dir, page)) =
            self.shared.borrow().open.as_ref().map(|o| (o.folder.clone(), o.dir.clone(), o.page))
        else {
            return;
        };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            let (state, flag) = (self.shared.clone(), self.watch.flag());
            wasm_bindgen_futures::spawn_local(async move {
                let level = crate::domain::files::person_files::read_peer_level(
                    &_dispatch,
                    &folder.owner,
                    &folder.folder_id,
                    &dir,
                    page,
                )
                .await;
                state.borrow_mut().land_level(&folder.owner, &folder.folder_id, &dir, page, level.into());
                flag.mark();
            });
        }
    }

    /// ⭐ *Save a copy to my files* — a new folder of ours, labelled as theirs is,
    /// holding what theirs holds now. **Frozen**: nothing follows it after, which
    /// is what *Can view* means; the notice says what was copied and what was not.
    fn save_copy_shared(&self, peers: &Peers, value: &str) {
        let Some(folder) = self.shared.borrow().find(value) else { return };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        self.say(FilesNotice::Info(crate::i18n::t("files.copy_saving", &[("name", &folder.label)])));
        #[cfg(target_arch = "wasm32")]
        {
            let saying = self.saying(peers);
            wasm_bindgen_futures::spawn_local(async move {
                let copied = crate::domain::files::person_files::copy_peer_folder(
                    &_dispatch,
                    &folder.owner,
                    &folder.folder_id,
                    &folder.label,
                )
                .await;
                saying.say(copy_notice(&folder.label, copied));
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = folder;
    }

    /// Save one file of the open shared folder to this device — its bytes read
    /// from the owner, now. ⚠ Nothing is kept here.
    fn save_shared(&self, peers: &Peers, rel: &str) {
        #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
        let (owner, folder_id, record) = {
            let state = self.shared.borrow();
            let Some(shared::OpenShared { folder, level: shared::Load::Ready(level), .. }) = state.open.as_ref() else {
                return;
            };
            let Some(file) = level.files.iter().find(|f| f.rel == rel) else { return };
            (folder.owner.clone(), folder.folder_id.clone(), file.record.clone())
        };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        #[cfg(target_arch = "wasm32")]
        {
            let (notice, flag, rel_owned) = (self.notice.clone(), self.watch.flag(), rel.to_string());
            wasm_bindgen_futures::spawn_local(async move {
                // A batch at a time into the download (`B-153` P3b-2), read
                // through the owner's folder: `get-request` on the file's path
                // (`B-189`).
                let path = crate::domain::files::person_files::file_path(&owner, &folder_id, &rel_owned);
                let source = crate::domain::files::file_offer::Holder::file(&owner, &path, record.content);
                let saved = crate::domain::files::device_save::save_to_device(&_dispatch, source, "", &record.content, &name, |_, _| {}).await;
                let said = match saved {
                    Ok(_) => FilesNotice::Info(crate::i18n::t("files.downloaded", &[("name", &name)])),
                    Err(why) => FilesNotice::Error(crate::i18n::t(
                        "filetransfer.save_failed",
                        &[("name", &name), ("why", &why)],
                    )),
                };
                *notice.borrow_mut() = Some(said);
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (owner, record, name);
    }

    /// ⭐ **Join the open shared folder on this peer** — [`crate::domain::files::folder_sync::join`]:
    /// the same id, our share back and our member record — then its first run, and
    /// the notice says *kept* only off that run's answer.
    fn keep_shared(&self, peers: &Peers, value: &str) {
        let Some(folder) = self.shared.borrow().find(value) else { return };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        let owner = crate::shell::views::display_name(peers, &folder.owner);
        let renew = peers.renew_peer(&self.peer_id, &folder.owner);
        self.say(FilesNotice::Info(crate::i18n::t("files.keeping", &[("name", &folder.label), ("place", &crate::i18n::t("files.place_hub", &[]))])));
        #[cfg(target_arch = "wasm32")]
        {
            let (saying, dispatch) = (self.saying(peers), _dispatch.clone());
            wasm_bindgen_futures::spawn_local(async move {
                use crate::domain::files::folder_sync::{Hold, JoinRefused};
                let said = match crate::domain::files::folder_sync::join(&dispatch, &folder).await {
                    Ok(()) => {
                        match crate::domain::files::folder_sync::sync_member_once(&dispatch, &folder.folder_id, &folder.owner, renew, Hold::Respect).await {
                            Some((r, status)) => sync_notice(&folder.label, &owner, &r, &status),
                            None => FilesNotice::Info(crate::i18n::t("files.keeping", &[("name", &folder.label), ("place", &crate::i18n::t("files.place_hub", &[]))])),
                        }
                    }
                    Err(JoinRefused::LiveViewOnly) => {
                        FilesNotice::Error(crate::i18n::t("files.keep_live_only", &[("name", &owner), ("place", &crate::i18n::t("files.place_hub", &[]))]))
                    }
                    Err(JoinRefused::Failed(why)) => FilesNotice::Error(
                        crate::i18n::t("files.keep_failed", &[("name", &folder.label), ("place", &crate::i18n::t("files.place_hub", &[])), ("why", &why)]),
                    ),
                };
                saying.say(said);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (folder, owner, renew);
    }

    /// *Sync now* on one folder: a run from each of its members, in turn.
    fn sync_now(&self, peers: &Peers, folder_id: &str) {
        self.sync_now_with(peers, folder_id, crate::domain::files::folder_sync::Hold::Respect)
    }

    /// *Sync now*, or *take their version anyway* past their open conflict
    /// ([`crate::domain::files::folder_sync::Hold`]).
    fn sync_now_with(&self, peers: &Peers, folder_id: &str, hold: crate::domain::files::folder_sync::Hold) {
        let remotes = crate::domain::files::folder_sync::members_of(peers, &self.peer_id, folder_id);
        if remotes.is_empty() {
            return;
        }
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        let label = crate::domain::files::person_files::display_labels(&crate::domain::files::person_files::list_folders(peers, &self.peer_id))
            .into_iter()
            .find(|(id, _)| id == folder_id)
            .map(|(_, l)| l)
            .unwrap_or_else(|| folder_id.to_string());
        // Each renew is built here, where `peers` is; the runs borrow nothing.
        let runs: Vec<_> = remotes
            .iter()
            .map(|r| (r.clone(), crate::shell::views::display_name(peers, r), peers.renew_peer(&self.peer_id, r)))
            .collect();
        *self.notice.borrow_mut() = None;
        self.watch.mark_dirty();
        #[cfg(target_arch = "wasm32")]
        {
            let (notice, flag, id) = (self.notice.clone(), self.watch.flag(), folder_id.to_string());
            flag.mark();
            wasm_bindgen_futures::spawn_local(async move {
                for (remote, name, renew) in runs {
                    if let Some((r, status)) = crate::domain::files::folder_sync::sync_member_once(&_dispatch, &id, &remote, renew, hold).await {
                        *notice.borrow_mut() = Some(sync_notice(&label, &name, &r, &status));
                    }
                    flag.mark();
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (runs, label, hold);
    }

    /// *Stop syncing*: every member record of the folder goes, and those peers
    /// leave our share of it ([`crate::domain::files::folder_sync::stop_syncing`]).
    /// The folder and its files stay.
    ///
    /// ⭐ **A folder made here: *Stop sharing*, with everyone** (11-29). The
    /// member records cover only *Can edit* people, so this also withdraws the
    /// share, and with it every viewer's grant (`ShareSync` revokes).
    fn stop_syncing(&self, peers: &Peers, folder_id: &str) {
        let remotes = crate::domain::files::folder_sync::members_of(peers, &self.peer_id, folder_id);
        let share_path = crate::app_paths::share_path(
            crate::app_paths::APP_ID,
            &self.peer_id,
            &crate::domain::share::Share::folder(&self.peer_id, folder_id, "", Vec::new(), 0).id(),
        );
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            let (saying, id) = (self.saying(peers), folder_id.to_string());
            wasm_bindgen_futures::spawn_local(async move {
                // Said once the stop is written, never at the click (`B-176`).
                // Awaited, never the synchronous read: *not read yet* must not
                // turn *Leave* into ending everyone's access (`AP96`).
                let made_here = match entity_sdk_files::members::origin_of_async(&_dispatch, &id).await {
                    Ok(origin) => origin.is_none(),
                    Err(why) => return saying.say(FilesNotice::Error(why)),
                };
                let mut stopped = crate::domain::files::folder_sync::stop_syncing(&_dispatch, &remotes, &id).await;
                if made_here && stopped.is_ok() {
                    stopped = _dispatch.remove(share_path).await.map_err(String::from);
                }
                let label = crate::domain::files::person_files::read_own_entity(&_dispatch, &crate::domain::files::person_files::folder_record_path(&_dispatch.local_peer_id(), &id))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|e| crate::domain::files::person_files::Folder::from_entity(&e).ok())
                    .map_or_else(|| id.clone(), |f| f.label);
                let said = match stopped {
                    Ok(()) if made_here => FilesNotice::Info(crate::i18n::t("files.share_stopped", &[("name", &label)])),
                    Ok(()) => FilesNotice::Info(crate::i18n::t("files.stopped_keeping", &[("place", &crate::i18n::t("files.place_hub", &[]))])),
                    Err(why) => FilesNotice::Error(why),
                };
                saying.say(said);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (remotes, share_path);
    }

    /// The conflict named by `"{folder_id}|{path}"`, with the members a side's
    /// bytes may be held from.
    fn find_conflict(&self, peers: &Peers, folder_id: &str, path: &str) -> Option<(Vec<String>, crate::domain::files::folder_sync::Conflict)> {
        let kept = crate::domain::files::folder_sync::members_of(peers, &self.peer_id, folder_id);
        let conflict = crate::domain::files::folder_sync::conflicts(peers, &self.peer_id, folder_id).into_iter().find(|c| c.path == path)?;
        Some((kept, conflict))
    }

    /// The person picked: one version, the other, or both (`B-136`).
    fn resolve_conflict(&self, peers: &Peers, value: &str) {
        let mut parts = value.splitn(3, '|');
        let (Some(side), Some(folder_id), Some(path)) = (parts.next(), parts.next(), parts.next()) else { return };
        let side = match side {
            "ours" => crate::domain::files::folder_sync::Side::Ours,
            "theirs" => crate::domain::files::folder_sync::Side::Theirs,
            "both" => crate::domain::files::folder_sync::Side::Both,
            _ => return,
        };
        let Some((kept, conflict)) = self.find_conflict(peers, folder_id, path) else { return };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        *self.compare.borrow_mut() = None;
        #[cfg(target_arch = "wasm32")]
        {
            let (saying, id, dispatch) = (self.saying(peers), folder_id.to_string(), _dispatch.clone());
            let label = crate::i18n::t("files.conflict_copy_label", &[]);
            wasm_bindgen_futures::spawn_local(async move {
                let name = conflict.path.clone();
                let said = match crate::domain::files::folder_sync::resolve(&dispatch, &id, &kept, &conflict, side, &label).await {
                    Ok(Some(copy)) => {
                        FilesNotice::Info(crate::i18n::t("files.conflict_kept_both", &[("name", &name), ("copy", &copy)]))
                    }
                    Ok(None) => FilesNotice::Info(crate::i18n::t("files.conflict_settled", &[("name", &name)])),
                    Err(why) => FilesNotice::Error(crate::i18n::t("files.conflict_failed", &[("name", &name), ("why", &why)])),
                };
                saying.say(said);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (kept, conflict, side);
    }

    /// Read both versions of one conflict for the person to compare, or close
    /// the comparison (`value` = `""`).
    fn compare_conflict(&self, peers: &Peers, value: &str) {
        let Some((folder_id, path)) = value.split_once('|') else {
            *self.compare.borrow_mut() = None;
            return;
        };
        let Some((kept, conflict)) = self.find_conflict(peers, folder_id, path) else { return };
        let Some(_dispatch) = peers.dispatch_handle(&self.peer_id) else {
            self.say(FilesNotice::Error(crate::domain::files::file_offer::not_routed_message(&self.peer_id)));
            return;
        };
        let view = |load| output::CompareView { path: path.to_string(), load };
        *self.compare.borrow_mut() = Some((folder_id.to_string(), view(output::CompareLoad::Loading)));
        #[cfg(target_arch = "wasm32")]
        {
            let (slot, flag, id) = (self.compare.clone(), self.watch.flag(), folder_id.to_string());
            wasm_bindgen_futures::spawn_local(async move {
                let load = match crate::domain::files::folder_sync::compare(&_dispatch, &kept, &conflict).await {
                    Ok(c) => output::CompareLoad::Ready(c),
                    Err(why) => output::CompareLoad::Failed(why),
                };
                let mut slot = slot.borrow_mut();
                // Only if the person is still comparing THIS one.
                if matches!(slot.as_ref(), Some((f, c)) if *f == id && c.path == conflict.path) {
                    *slot = Some((id, output::CompareView { path: conflict.path.clone(), load }));
                }
                drop(slot);
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (kept, conflict, view);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download(&self, name: &str, _bytes: &[u8]) {
        self.say(FilesNotice::Info(crate::i18n::t("files.downloaded", &[("name", name)])));
    }

    /// Download an app's working file. Read after an await (`read_loaded`: a
    /// chunk may be on disk, not in memory), so the notice lands when it is done.
    #[cfg(target_arch = "wasm32")]
    fn download_work(&self, writer: crate::adapters::entity::dispatch_handle::DispatchHandle, prefix: String, path: String) {
        let notice = self.notice.clone();
        let flag = self.watch.flag();
        wasm_bindgen_futures::spawn_local(async move {
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            let said = match crate::domain::apps::workspace::read_loaded(&writer, &prefix, &path).await {
                Ok(bytes) => match crate::adapters::entity::ops::download::save_bytes(&name, &bytes) {
                    Ok(()) => FilesNotice::Info(crate::i18n::t("files.downloaded", &[("name", &name)])),
                    Err(why) => FilesNotice::Error(crate::i18n::t(
                        "filetransfer.save_failed",
                        &[("name", &name), ("why", &why)],
                    )),
                },
                Err(why) => FilesNotice::Error(crate::i18n::t(
                    "filetransfer.save_failed",
                    &[("name", &path), ("why", &why.to_string())],
                )),
            };
            *notice.borrow_mut() = Some(said);
            flag.mark();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_work(&self, writer: crate::adapters::entity::dispatch_handle::DispatchHandle, prefix: String, path: String) {
        match crate::domain::apps::workspace::read(&writer, &prefix, &path) {
            Ok(bytes) => self.download(path.rsplit('/').next().unwrap_or(&path), &bytes),
            Err(why) => self.say(FilesNotice::Error(crate::i18n::t(
                "filetransfer.save_failed",
                &[("name", &path), ("why", &why.to_string())],
            ))),
        }
    }
}

/// The person's files over `Peers`' subscribed reads — what the Files window
/// changes them through ([`crate::domain::apps::app_fs::FsTree`], `B-131`). The reads are the
/// window's own subscriptions (`person_files::watch_prefixes`), so this works on
/// both arms; the writes go through the peer's writer.
struct PeersFs<'a> {
    peers: &'a Peers,
    peer_id: &'a str,
    writer: crate::adapters::entity::dispatch_handle::DispatchHandle,
}

impl crate::domain::apps::app_fs::FsTree for PeersFs<'_> {
    fn get(&self, path: &str) -> Option<Entity> {
        self.peers.get_entity(self.peer_id, path)
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        self.peers.tree_listing(self.peer_id, prefix).into_iter().map(|e| e.path).collect()
    }
    fn content_get(&self, hash: &entity_hash::Hash) -> Option<Entity> {
        self.peers.content_by_hash(self.peer_id, hash)
    }
    fn put_detached(&self, path: String, entity: Entity) {
        DispatchExt::put_detached(&self.writer, path, entity)
    }
    fn remove_detached(&self, path: String) {
        DispatchExt::remove_detached(&self.writer, path)
    }
    fn remove_over(&self, path: String, expected: entity_hash::Hash) -> crate::domain::apps::app_fs::CreateFuture {
        crate::domain::apps::app_fs::FsTree::remove_over(&self.writer, path, expected)
    }
    fn create(&self, path: String, entity: Entity) -> crate::domain::apps::app_fs::CreateFuture {
        crate::domain::apps::app_fs::FsTree::create(&self.writer, path, entity)
    }
}

/// A refusal in the person's words, naming the thing.
fn reason_text(r: &crate::domain::apps::app_fs::Reason, name: &str) -> String {
    use crate::domain::apps::app_fs::Reason;
    let key = match r {
        Reason::Exists => "files.err_exists",
        Reason::NotFound => "files.err_gone",
        Reason::BadPath => "files.err_into_itself",
        Reason::NotFolder => "files.err_not_folder",
        Reason::Conflict(_) => "files.err_changed",
        _ => "files.err_other",
    };
    let why = match r {
        Reason::Unavailable(w) => w.clone(),
        other => other.code().to_string(),
    };
    crate::i18n::t(key, &[("name", name), ("why", &why)])
}

/// What one sync says, **kept only off the byte pass** (`B-122`).
///
/// ⛔ **A count comes from the population its branch tested** (`B-225`, `AP83`):
/// the branch is chosen off `status`, so the count is `status.missing`, never the
/// report's. And a sync that never reached the owner is *nothing has come over*,
/// carrying `status.why` — not *files are missing*, which printed `0`.
fn sync_notice(
    label: &str,
    owner: &str,
    r: &crate::domain::files::folder_sync::SyncReport,
    status: &crate::domain::files::folder_sync::Status,
) -> FilesNotice {
    let t = crate::i18n::t;
    if !r.conflicts.is_empty() {
        return FilesNotice::Error(t("files.sync_conflicts", &[("name", label), ("n", &r.conflicts.len().to_string())]));
    }
    if status.waiting && status.missing.is_empty() {
        return FilesNotice::Info(t("files.sync_waiting", &[("name", label), ("owner", owner)]));
    }
    if status.unversioned && !status.kept {
        return FilesNotice::Info(t("files.kept_status_unversioned", &[("name", owner)]));
    }
    let n = status.missing.len().to_string();
    match (status.kept, status.current, &status.why) {
        (true, true, _) => FilesNotice::Info(t("files.sync_current", &[("name", label), ("owner", owner)])),
        (true, false, _) => FilesNotice::Info(t("files.sync_kept_not_current", &[("name", label), ("owner", owner)])),
        (false, _, None) if !status.missing.is_empty() => FilesNotice::Error(t(
            "files.sync_missing",
            &[("name", label), ("n", &n), ("owner", owner)],
        )),
        (false, _, Some(why)) if !status.missing.is_empty() => FilesNotice::Error(t(
            "files.sync_missing_why",
            &[("name", label), ("n", &n), ("why", why)],
        )),
        (false, _, why) if !status.landed => FilesNotice::Error(match why {
            Some(why) => t("files.sync_not_landed", &[("name", label), ("owner", owner), ("why", why)]),
            None => t("files.sync_not_landed_bare", &[("name", label), ("owner", owner)]),
        }),
        (false, _, why) => FilesNotice::Error(t(
            "files.sync_incomplete",
            &[("name", label), ("why", why.as_deref().unwrap_or("?"))],
        )),
    }
}

/// What *Save a copy to my files* says — what was copied, and **every reason a
/// copy is short** (a cap, a file that could not be read), never a bare *saved*.
fn copy_notice(label: &str, copied: Result<crate::domain::files::person_files::FolderCopy, String>) -> FilesNotice {
    let t = crate::i18n::t;
    let c = match copied {
        Ok(c) => c,
        Err(why) => return FilesNotice::Error(t("files.copy_failed", &[("name", label), ("why", &why)])),
    };
    let n = c.copied.to_string();
    if let Some((_, why)) = c.failed.first() {
        return FilesNotice::Error(t(
            "files.copy_partial",
            &[("name", label), ("n", &n), ("missing", &c.failed.len().to_string()), ("why", why)],
        ));
    }
    if c.truncated || c.unreadable > 0 {
        return FilesNotice::Error(t("files.copy_short", &[("name", label), ("n", &n)]));
    }
    FilesNotice::Info(t("files.copy_saved", &[("name", label), ("place", &t("files.place_hub", &[])), ("n", &n)]))
}

/// Where a picked or dropped file goes (`S-2`): one of the person's folders, or
/// the root of My files when it does not exist yet and must be made first.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AddTarget {
    Folder { folder: String, rel: String },
    NewRoot { rel: String },
    /// A folder of the person's, made on the way and labelled — a directory
    /// picked at the top of the Files Hub.
    NewFolder { label: String, rel: String },
}

/// Which policy keys a folder-share press changes, and whether it takes
/// anything away — what [`crate::domain::share::permission_landed`] waits on.
/// Every verb changes the one grantee's key — a role is that member's
/// (11-29 (b)). *Drop* ends their access; *view* narrows it (the versions
/// grant goes, the folder stays open to them), which is told differently.
fn folder_share_effect(verb: &str, grantee: &str) -> (Vec<String>, crate::shell::monitor::save_ack::ShareEffect) {
    use crate::shell::monitor::save_ack::ShareEffect;
    let effect = match verb {
        "drop" => ShareEffect::Withdraw,
        "view" => ShareEffect::Narrow,
        _ => ShareEffect::Grant,
    };
    (vec![crate::domain::share::policy_key_for(grantee)], effect)
}

/// ⭐⭐ **The folder-share decision, as one function** — so `make test` gates it
/// on both arms rather than only a browser reaching it (`B-9`, `B-106`).
///
/// ⛔⛔ **AN UNREADABLE READ IS NOT AN EMPTY AUDIENCE, AND THIS IS THE ONE RULE
/// THE FUNCTION EXISTS FOR.** `existing` is the awaited read of the folder's
/// share row. On `Err` it **writes nothing** — because the alternative is
/// treating *I could not find out who this is shared with* as *it is shared with
/// nobody*, and then adding one peer silently un-shares the folder with everyone
/// else. The row would still be there, still look shared, and name one person.
/// (`AP30`'s corollary: an errored round trip is not an answer.)
///
/// ⛔ **And the write is bound to that read** (`B-193` R3). Two adds at once
/// (two tabs, or Files and Sharing) each read `[A]`; a blind put of `[A, B]`
/// and one of `[A, C]` dropped a member the person had just been told was on
/// it. The decision is re-made on whatever landed in between, so an add is a
/// SET over the audience as it is now, never over the one first read.
#[allow(clippy::too_many_arguments)] // each argument is a distinct fact the caller already holds; a params struct would be built once and destructured once
pub(crate) async fn apply_folder_share(
    writer: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    peer_id: &str,
    folder_id: &str,
    label: &str,
    verb: &str,
    grantee: &str,
    existing: Result<Option<Entity>, String>,
    now: u64,
) -> FilesNotice {
    use crate::adapters::entity::peers::{Change, Rewrite};
    let failed = |why: &str| FilesNotice::Error(crate::i18n::t("files.share_failed", &[("name", label), ("why", why)]));
    let existing = match existing {
        Ok(found) => found,
        Err(why) => return failed(&why),
    };
    let decide = |now_at: Option<&Entity>| folder_share_decision(peer_id, folder_id, label, verb, grantee, now_at, now);
    // What the write that landed was decided as: the derive runs again on every
    // re-read, and the notice says what was written, not what was first planned.
    let decided: RefCell<Result<FolderShare, String>> = RefCell::new(Err(String::new()));
    let derive = |now_at: Option<&Entity>| {
        let d = decide(now_at);
        let change = match &d {
            Ok(FolderShare::Publish(share)) => crate::domain::share::share_entity(share).ok().map(Change::Put),
            Ok(FolderShare::Withdraw) => Some(Change::Remove),
            Err(_) => None,
        };
        *decided.borrow_mut() = d;
        change
    };
    let path = crate::app_paths::share_path(crate::app_paths::APP_ID, peer_id, &folder_share_id(peer_id, folder_id, label));
    let wrote = crate::adapters::entity::peers::change_from(writer.clone(), path, existing.as_ref(), derive).await;
    let decided = decided.into_inner();
    let said = match (wrote, &decided) {
        (_, Err(why)) => return failed(why),
        (Rewrite::Refused | Rewrite::NotYet, _) => return failed(&crate::i18n::t("files.share_refused", &[])),
        // `Left` from a withdrawal is a row that was not there: stopped either way.
        (_, Ok(FolderShare::Withdraw)) => FilesNotice::Info(crate::i18n::t("files.share_stopped", &[("name", label)])),
        (Rewrite::Left, Ok(FolderShare::Publish(_))) => return failed(&crate::i18n::t("files.share_refused", &[])),
        (_, Ok(FolderShare::Publish(share))) => FilesNotice::Info(match verb {
            "drop" => crate::i18n::t("files.share_stopped", &[("name", label)]),
            "edit" | "add-edit" if share.versions_for(grantee) => crate::i18n::t("files.role_edit_set", &[("name", label)]),
            "view" => crate::i18n::t("files.role_view_set", &[("name", label)]),
            _ => crate::i18n::t("files.shared", &[("name", label)]),
        }),
    };
    // ⭐ **Sharing to sync IS joining, from this side** (`DESIGN-2026-11-27-s` §3 row 1):
    // a person who can edit is a member this peer pulls the folder from, by this
    // person's act and no other. The member records follow the share that was
    // written, **per person** (11-29 (b)): on for *Can edit*, off for *Can view*,
    // gone with the peer.
    let member = |remote: &str| entity_sdk_files::members::member_path(peer_id, folder_id, remote);
    match &decided {
        Ok(FolderShare::Publish(share)) => {
            for remote in share.grantees() {
                if share.versions_for(remote) {
                    writer.put_detached(member(remote), entity_sdk_files::members::member_entity());
                } else {
                    writer.remove_detached(member(remote));
                }
            }
            if verb == "drop" {
                writer.remove_detached(member(grantee));
            }
        }
        Ok(FolderShare::Withdraw) => writer.remove_detached(member(grantee)),
        Err(_) => {}
    }
    said
}

/// What one folder-share press writes over the row as it is now.
enum FolderShare {
    Publish(Box<crate::domain::share::Share>),
    /// ⚠ **The last member leaving WITHDRAWS the row**, rather than leaving a
    /// record with nobody on it. `Audience::is_self_only` is a legitimate state
    /// (§2.2: *an authored share with no members yet*) and it is the wrong one to
    /// land in from here — *stop sharing* means the folder is not shared, and a
    /// row in the Sharing window saying it is shared with nobody is a sentence
    /// nobody asked for.
    Withdraw,
}

/// The folder's share id, computable without reading anything: it is derived
/// from the target prefix.
fn folder_share_id(peer_id: &str, folder_id: &str, label: &str) -> String {
    crate::domain::share::Share::folder(peer_id, folder_id, label, Vec::new(), 0).id()
}

/// [`apply_folder_share`]'s decision over one read of the row. `Err` writes
/// nothing, and is said.
fn folder_share_decision(
    peer_id: &str,
    folder_id: &str,
    label: &str,
    verb: &str,
    grantee: &str,
    existing: Option<&Entity>,
    now: u64,
) -> Result<FolderShare, String> {
    // A row of another type at our own share path is also *not an answer* — it
    // is somebody else's entity, and overwriting it from an audience we could
    // not read is the same defect one step along.
    let current = existing.map(|e| crate::domain::share::decode_share(e, peer_id)).transpose().map_err(|e| e.to_string())?;
    let current_exists = current.is_some();
    let base = current.unwrap_or_else(|| crate::domain::share::Share::folder(peer_id, folder_id, label, Vec::new(), now));
    let updated = match verb {
        // Invited as *Can view* — the fail-closed default — or as *Can edit*.
        "add" => base.with_member(grantee, now),
        "add-edit" => base.with_member(grantee, now).and_then(|s| s.with_member_versions(grantee, true)),
        "drop" => base.without_member(grantee),
        // ⭐⭐ One person's role (11-29 (b)): F-12's versions grant is *Can edit*,
        // and it is that member's, never the share's — nobody else's role moves.
        // Only for someone already on it: a role for nobody is a sentence nobody
        // asked for, and the control is drawn only on a member's row.
        "edit" | "view" if current_exists => base.with_member_versions(grantee, verb == "edit"),
        "edit" | "view" => return Err(crate::i18n::t("files.sync_share_first", &[])),
        other => return Err(format!("unknown share verb {other:?}")), // i18n-ignore — a hand-made event value, not a person's sentence
    }?;
    if verb == "drop" && updated.grantees().is_empty() {
        return Ok(FolderShare::Withdraw);
    }
    Ok(FolderShare::Publish(Box::new(updated)))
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
        crate::shell::windowing::window_hydration::spawn_hydration(self.hydration_job(_peers));
    }

    /// ⭐ **Aimed at one of the person's folders** (`B-232` item 6): the Sharing
    /// window's folder rows link here. `/files/{id}` on this window's peer opens
    /// that folder in the Files Hub, through the same two events a person's
    /// clicks raise, so an aimed open is an ordinary move.
    fn aim(&mut self, target: &crate::base::entity_ref::EntityRef, peers: &Peers) -> crate::shell::windowing::window::Aim {
        use crate::shell::windowing::window::Aim;
        let Some(id) = crate::domain::open_target::payload(target, FOLDER_SEGMENT) else {
            return Aim::NotMine;
        };
        let id = id.trim_end_matches('/');
        if !crate::domain::files::person_files::valid_folder_id(id) {
            // An `Aim` detail is a D13 log field, never a label.
            return Aim::Unusable("names no folder id"); // i18n-ignore
        }
        // ⭐ Another peer's folder is one shared with this one (a notice's *Open*): *Shared with me*, asked again,
        // and that folder opened when its owner answers (`SharedState::take_want`, in `tick`).
        if target.peer() != self.peer_id {
            self.handle_action(&Action::WindowEvent { window_id: 0, event: shared::SHARED_EVENT.into(), value: String::new() }, peers);
            self.shared.borrow_mut().want = Some(format!("{}|{id}", target.peer()));
            return Aim::Aimed;
        }
        for (event, value) in [(PLACE_EVENT, Place::MyFiles.key()), (FOLDER_EVENT, id)] {
            self.handle_action(&Action::WindowEvent { window_id: 0, event: event.into(), value: value.into() }, peers);
        }
        Aim::Aimed
    }

    /// Pick up a folder kept since the last look — by this window's *Keep*,
    /// or by a follow-back the background sync recorded — at most once a
    /// second, since this runs every frame.
    fn tick(&mut self, peers: &Peers) {
        let want = self.shared.borrow_mut().take_want();
        if let Some(value) = want {
            self.open_shared(peers, &value);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let now = js_sys::Date::now();
            if now - self.kept_checked_at >= 1000.0 {
                self.kept_checked_at = now;
                self.watch_kept_conflicts(peers);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = peers;
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        *self.save_mark.borrow_mut() = Some(peers.written_so_far(&self.peer_id));
        self.watch_kept_conflicts(peers);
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
                        // ⛔ Held while the hydration read is out (`B-193` R8).
                        if !crate::shell::windowing::window_hydration::held(&self.state_path()) {
                            peers.dispatch_write(&self.peer_id, self.state_path(), entity);
                        }
                    }
                    // ⚠ A folder path belongs to the place it came from. Not
                    // clearing it would carry `apps/iade` from Workspace into
                    // My files, where `output`'s fallback would silently drop it
                    // — correct, but by accident and one render late.
                    self.cwd.borrow_mut().clear();
                    *self.notice.borrow_mut() = None;
                    *self.form.borrow_mut() = None;
                    self.search.borrow_mut().clear();
                    self.find.set(None);
                    self.shared.borrow_mut().showing = false;
                }
            }
            shared::SHARED_EVENT => {
                *self.notice.borrow_mut() = None;
                self.refresh_shared(peers);
            }
            shared::SHARED_OPEN_EVENT => self.open_shared(peers, value),
            shared::SHARED_DIR_EVENT => self.shared_dir(peers, value),
            shared::SHARED_PAGE_EVENT => self.shared_page(peers, value),
            shared::SAVE_COPY_EVENT => self.save_copy_shared(peers, value),
            shared::SHARED_SAVE_EVENT => self.save_shared(peers, value),
            shared::KEEP_EVENT => self.keep_shared(peers, value),
            shared::SYNC_NOW_EVENT => self.sync_now(peers, value),
            shared::TAKE_ANYWAY_EVENT => self.sync_now_with(peers, value, crate::domain::files::folder_sync::Hold::TakeAnyway),
            shared::STOP_KEEP_EVENT => self.stop_syncing(peers, value),
            shared::RESOLVE_EVENT => self.resolve_conflict(peers, value),
            shared::COMPARE_EVENT => self.compare_conflict(peers, value),
            shared::ROW_CONFLICT_EVENT => {
                // The conflict's card is at the folder's top: `{folder_id}`, or `""` for the root
                // folder, whose paths carry no id (`open_folder`).
                if let Some((folder_id, _)) = value.split_once('|') {
                    let root = crate::domain::files::person_files::root_folder_id(peers, &self.peer_id);
                    *self.cwd.borrow_mut() =
                        if root.as_deref() == Some(folder_id) { String::new() } else { folder_id.to_string() };
                    self.search.borrow_mut().clear();
                    self.find.set(None);
                    *self.form.borrow_mut() = None;
                }
                self.compare_conflict(peers, value);
                self.watch.mark_dirty();
            }
            shared::KEEP_BOTH_RULE_EVENT => self.set_keep_both(peers, value),
            shared::KEEP_COPY_EVENT => self.keep_copy(peers, value),
            shared::COMPARE_COPY_EVENT => self.compare_copy(peers, value),
            // ⭐ `B-83`. No validation here: an unresolvable path is handled in
            // `output`, which is the only place that knows the current tree, and
            // a second check here would be a second answer to one question.
            FOLDER_EVENT => {
                *self.cwd.borrow_mut() = value.clone();
                self.share_edit.set(false); // another folder's invitation starts at *Can view*
                self.share_confirm.borrow_mut().take();
                // Opening a folder from a search result ends the search, as in
                // every file manager.
                self.search.borrow_mut().clear();
                self.find.set(None);
                *self.form.borrow_mut() = None;
                self.watch.mark_dirty();
            }
            REMOVE_EVENT => {
                if let Some(file) = FileRef::decode(value) {
                    self.remove(peers, &file);
                }
            }
            DOWNLOAD_SAVE_EVENT => match FileRef::decode(value) {
                Some(file) => self.download_save(peers, &file, value),
                None => self.say(FilesNotice::Error(crate::i18n::t("saves.err_no_save", &[("app", value)]))),
            },
            DOWNLOAD_WORK_EVENT => {
                if let Some(FileRef::Work { key, path }) = FileRef::decode(value) {
                    let Some(writer) = peers.dispatch_handle(&self.peer_id) else { return };
                    let prefix = crate::app_paths::app_workspace_prefix(crate::app_paths::APP_ID, &self.peer_id, &key);
                    self.download_work(writer, prefix, path);
                }
            }
            IMPORT_EVENT => self.import(peers),
            ADD_EVENT => self.add(peers),
            UPLOAD_EVENT => match value.as_str() {
                "go" => {
                    *self.form.borrow_mut() = None;
                    let held: Vec<_> = self.held.borrow_mut().drain(..).collect();
                    self.start_upload(peers, held);
                }
                "stop" => self.upload.stop(),
                _ => {}
            },
            NEW_FOLDER_EVENT => {
                *self.form.borrow_mut() = None;
                self.make_folder(peers, value);
            }
            FORM_EVENT => {
                let form = match value.split_once('|') {
                    _ if value == "new-folder" => Some(output::Form::NewFolder),
                    Some(("rename", e)) => output::Entry::decode(e).map(|entry| {
                        let name = self.entry_name(peers, &entry);
                        output::Form::Rename { entry, name }
                    }),
                    Some(("delete", e)) => output::Entry::decode(e).map(|entry| {
                        let name = self.entry_name(peers, &entry);
                        output::Form::Delete { entry, name }
                    }),
                    Some(("openwith", e)) => output::Entry::decode(e).filter(|e| matches!(e, output::Entry::File(FileRef::InFolder { .. }))).map(|entry| {
                        let name = self.entry_name(peers, &entry);
                        output::Form::OpenWith { entry, name }
                    }),
                    Some(("access", e)) => output::Entry::decode(e).filter(|e| e.granted_at().is_some()).map(|entry| {
                        let name = self.entry_name(peers, &entry);
                        output::Form::AppAccess { entry, name }
                    }),
                    // ⭐ `B-232` item 7: name a person, from their row.
                    Some(("name", pid)) if !pid.is_empty() => Some(output::Form::NamePeer {
                        peer: pid.to_string(),
                        shown: crate::shell::views::display_name(peers, pid),
                    }),
                    _ => None,
                };
                // Closing the question about a big upload drops what it held.
                if form.is_none() {
                    self.held.borrow_mut().clear();
                }
                *self.form.borrow_mut() = form;
            }
            RENAME_EVENT => self.rename(peers, value),
            LIFT_EVENT => self.lift_dir(peers, value),
            NAME_PEER_EVENT => {
                // The form names the peer, so a press names who was asked about.
                let asked = match self.form.borrow().as_ref() {
                    Some(output::Form::NamePeer { peer, .. }) => Some(peer.clone()),
                    _ => None,
                };
                if let Some(peer) = asked {
                    crate::adapters::connectivity::connections::ConnectionsWriter::new(peers).set_name(&peer, value);
                    *self.form.borrow_mut() = None;
                    self.watch.mark_dirty();
                }
            }
            OPEN_WITH_EVENT => self.open_with(peers, value),
            TAKE_BACK_EVENT => self.take_back(peers, value),
            DELETE_EVENT => {
                if let Some(entry) = output::Entry::decode(value) {
                    self.delete(peers, &entry);
                }
            }
            MOVE_EVENT => match value.split_once('|') {
                Some(("start", e)) => {
                    *self.moving.borrow_mut() = output::Entry::decode(e).filter(output::Entry::movable);
                    *self.form.borrow_mut() = None;
                }
                _ if value == "here" => self.move_here(peers),
                _ => *self.moving.borrow_mut() = None,
            },
            SEARCH_EVENT => *self.search.borrow_mut() = value.clone(),
            FIND_EVENT => {
                let picked = crate::base::file_types::Find::from_key(value);
                self.find.set(if picked == self.find.get() { None } else { picked });
            }
            SHARE_TARGET_EVENT => *self.share_target.borrow_mut() = value.clone(),
            SHARE_ROLE_EVENT => self.share_edit.set(value == "edit"),
            SHARE_FOLDER_EVENT => {
                // ⭐⭐ Sharing the whole Files Hub is asked first (11-30): the
                // operator's first test shared it while looking at *Pictures*.
                let pressed = match value.as_str() {
                    "cancel" => {
                        self.share_confirm.borrow_mut().take();
                        None
                    }
                    "confirm" => self.share_confirm.borrow_mut().take(),
                    v if v.starts_with("add") && self.at_root_top(peers) => {
                        *self.share_confirm.borrow_mut() = Some(v.to_string());
                        None
                    }
                    v => Some(v.to_string()),
                };
                if let Some(value) = pressed {
                    // ⛔ The invitation's role is for ONE invitation: the next
                    // one starts at *Can view* again, the fail-closed default.
                    if value.starts_with("add") {
                        self.share_edit.set(false);
                    }
                    self.share_folder(peers, &value)
                }
            }
            EXPORT_FOLDER_EVENT => self.export_folder(peers, value),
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

    /// `B-270`: audited 12-05 (d). *Open with*'s More and the drop highlight
    /// resolve their elements through `morph::live`; the rows, the people and
    /// every block of the pane that comes and goes are keyed; a row's *More*
    /// closes on a choice.
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        let finished = self.share_ack.borrow().as_ref().is_some_and(|ack| ack.follow(peers, self.notice_slot()));
        if finished {
            *self.share_ack.borrow_mut() = None;
        }
        let output = self.output(peers);
        crate::shell::dom::files::render(container, &output, ctx, self.inbox.clone(), self.adds.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// An R12 state key for the fixtures (`S-1`).
    const CHESS: &str = "chess-0123456789abcdef";
    use crate::domain::apps::format::AppSave;
    use crate::domain::apps::paths;
    use crate::app_paths::{self, APP_ID};

    fn event(event: &str, value: &str) -> Action {
        Action::WindowEvent { window_id: 1, event: event.into(), value: value.into() }
    }

    /// `B-225`, the hand run's sentence: a member whose owner was never reached
    /// read *"files not on this peer yet: 0"*. The notice must say nothing came
    /// over, name why, and print no count from a population it did not test.
    #[test]
    fn a_sync_that_never_reached_the_owner_says_so_and_names_why() {
        use crate::domain::files::folder_sync::{Status, SyncReport};
        use crate::domain::files::person_files::{PullOutcome, Refusal};
        let report = |pull| SyncReport {
            pull,
            files: 0,
            held: 0,
            fetched_chunks: 0,
            chunks: 0,
            missing: Vec::new(),
            conflicts: Vec::new(),
            unlisted: None,
            remote_unversioned: false,
        };
        let r = report(PullOutcome::Refused(Refusal::here("connect to 2KBgg4xa timed out")));
        let status = Status::after(&r, None);
        assert!(!status.kept && !status.landed, "the precondition: {status:?}");
        // The catalogue wraps each placeholder in bidi isolates; read the words.
        let plain = |n: FilesNotice| match n {
            FilesNotice::Error(s) => s.replace(['\u{2068}', '\u{2069}'], ""),
            FilesNotice::Info(s) => panic!("an unreached owner is a failure, not: {s}"),
        };
        let said = plain(sync_notice("Docs", "2KBgg4xa", &r, &status));
        assert!(said.contains("timed out"), "why is carried: {said}");
        assert!(!said.contains(": 0"), "no count from another population: {said}");
        assert!(said.contains("Nothing in Docs has come over"), "{said}");

        // Landed once, missing bytes now: the count is the status's.
        let landed = Status { landed: true, missing: vec!["a.md".into(), "b.md".into()], ..Default::default() };
        let said = plain(sync_notice("Docs", "2KBgg4xa", &r, &landed));
        assert!(said.contains(": 2."), "two missing, counted from the status: {said}");
    }

    #[test]
    fn window_type_is_named_files() {
        assert_eq!(FilesWindow::window_type().name, "Files");
    }

    /// ⭐ `B-232` item 7: **a person named from their row is that name
    /// everywhere `display_name` is read**, and an empty name forgets it. The
    /// press names the peer the form asked about, not whatever is typed later.
    #[tokio::test]
    async fn naming_a_person_from_their_row_names_them_everywhere_and_empty_forgets() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let them = "12D3KooWThemThemThemThemThemThemThemThemThem";
        let short = crate::shell::views::short_pid(them);
        assert_eq!(crate::shell::views::display_name(&peers, them), short, "control: unnamed reads as a short id");
        let mut w = FilesWindow::new(1, pid.clone());
        let settle = |want: String| {
            let peers = &peers;
            async move {
                for _ in 0..50 {
                    if crate::shell::views::display_name(peers, them) == want {
                        return true;
                    }
                    crate::adapters::entity::dispatch_handle::delay_ms(20).await;
                }
                false
            }
        };

        w.handle_action(&event(FORM_EVENT, &format!("name|{them}")), &peers);
        assert!(matches!(w.form.borrow().as_ref(), Some(output::Form::NamePeer { peer, shown }) if peer == them && *shown == short));
        w.handle_action(&event(NAME_PEER_EVENT, "  Ana  "), &peers);
        assert!(w.form.borrow().is_none(), "the form closes on a save");
        assert!(settle("Ana".into()).await, "named, and trimmed: {}", crate::shell::views::display_name(&peers, them));

        // A press with no form open names nobody.
        w.handle_action(&event(NAME_PEER_EVENT, "Bo"), &peers);
        assert!(settle("Ana".into()).await);

        w.handle_action(&event(FORM_EVENT, &format!("name|{them}")), &peers);
        w.handle_action(&event(NAME_PEER_EVENT, ""), &peers);
        assert!(settle(short.clone()).await, "an empty name forgets it");
    }

    /// ⭐ `B-232` item 6: the Sharing window's folder link opens that folder
    /// here — the place becomes the Files Hub and the folder is the one shown,
    /// from wherever the window was. An invalid id and another kind of address
    /// are refused, not half-honoured; another peer's folder is one shared with
    /// this peer, so it goes to *Shared with me* and waits for its owner.
    #[test]
    fn aimed_at_a_folder_it_opens_that_folder_in_the_files_hub() {
        use crate::shell::windowing::window::{Aim, WindowView};
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::Workspace.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, "src"), &peers);

        assert_eq!(w.aim(&folder_target(&pid, "f0a1"), &peers), Aim::Aimed);
        assert_eq!(w.chosen.lock().unwrap().chosen, Some(Place::MyFiles));
        assert_eq!(*w.cwd.borrow(), "f0a1");

        assert!(matches!(w.aim(&folder_target(&pid, ".."), &peers), Aim::Unusable(_)));
        assert_eq!(w.aim(&crate::domain::open_target::feed(&pid), &peers), Aim::NotMine);
        assert_eq!(*w.cwd.borrow(), "f0a1", "a refused aim moves nothing");

        // A notice's *Open* on a folder shared with me (B-392).
        assert_eq!(w.aim(&folder_target("SOMEONE-ELSE", "f0a1"), &peers), Aim::Aimed);
        let shared = w.shared.borrow();
        assert!(shared.showing, "another peer's folder is shown through Shared with me");
        assert_eq!(shared.want.as_deref(), Some("SOMEONE-ELSE|f0a1"), "and opened when its owner answers");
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

        let bundle = crate::domain::apps::saves::SaveBundle {
            set: paths::GAMES_SET.into(),
            id: "chess".into(),
            key: CHESS.into(),
            app_name: "Chess".into(),
            state: "{\"board\":\"e4\"}".into(),
            saved_at_ms: 1,
        };
        *w.inbox.borrow_mut() = Some((bundle.file_name(), bundle.to_bytes()));
        w.handle_action(&event(IMPORT_EVENT, ""), &peers);
        assert!(matches!(w.notice.borrow().clone(), Some(FilesNotice::Info(_))));
        let live = peers.get_entity(&pid, &app_paths::app_save_path(APP_ID, &pid, CHESS));
        assert_eq!(live.map(|e| AppSave::from_entity(&e).state), Some("{\"board\":\"e4\"}".into()));
        assert!(w.inbox.borrow().is_none(), "the inbox is emptied");
    }

    /// Seed one of an app's working files at `path` — the only place in the
    /// model with **stored** nesting, and therefore the only one that grows
    /// folders (`file_tree::path_of`).
    fn seed_work(peers: &Peers, pid: &str, app: &str, path: &str, bytes: &[u8]) {
        let entity = crate::domain::apps::workspace::WorkFile {
            size: bytes.len() as u64,
            mode: 0,
            mtime: 0,
            blob: entity_hash::Hash::sha256_over_bytes(bytes),
        }
        .to_entity();
        let prefix = app_paths::app_workspace_prefix(APP_ID, pid, &format!("{app}-0123456789abcdef"));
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
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("live").to_entity());
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, CHESS, 5), AppSave::new("old").to_entity());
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

    /// Seed one of the person's folders at the convention's address, with its
    /// label record and `files` inside it — exactly as `person_files` writes it.
    fn seed_person_folder(peers: &Peers, pid: &str, label: &str, files: &[(&str, &[u8])]) -> String {
        let id = crate::domain::files::person_files::mint_folder_id();
        peers.seed_write(
            pid,
            crate::domain::files::person_files::folder_record_path(pid, &id),
            crate::domain::files::person_files::Folder::labelled(label).to_entity().unwrap(),
        );
        for (rel, bytes) in files {
            peers.seed_write(
                pid,
                crate::domain::files::person_files::file_path(pid, &id, rel),
                // Pre-A14 records, still in people's folders: they carry their size
                // without the bytes being here, which the export rows below rely on.
                crate::domain::files::person_files::legacy_record_entity(&crate::domain::files::person_files::FileRecord {
                    content: entity_hash::Hash::sha256_over_bytes(bytes),
                    size: Some(bytes.len() as u64),
                    executable: false,
                    media_type: None,
                    modified_at: None,
                }),
            );
        }
        id
    }

    /// ⭐⭐ **`B-106` step 2 — the person's folders are IN the window, beside the
    /// legacy flat files, and they are addressed by id and read by label.**
    ///
    /// The whole claim of the increment, driven through the surface a person
    /// uses: a folder appears, it is labelled, walking into it narrows the list,
    /// and the legacy flat file is still right there at the root.
    #[tokio::test]
    async fn my_files_shows_the_persons_folders_beside_the_legacy_flat_files() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // The legacy source: a flat `user-file` at the app-namespace address.
        peers.seed_write(
            &pid,
            app_paths::user_file_path(APP_ID, &pid, "00ab"),
            crate::domain::files::file_offer::manifest_entity_as(
                &crate::domain::files::file_offer::FileOffer {
                    name: "legacy.txt".into(),
                    size: 3,
                    blob: entity_hash::Hash::sha256_over_bytes(b"old"),
                    from: pid.clone(),
                    source: None,
                },
                crate::domain::files::user_files::USER_FILE_TYPE,
            )
            .unwrap(),
        );
        // The convention's source: a folder with a nested file.
        let id = seed_person_folder(&peers, &pid, "Holiday", &[("notes.md", b"n"), ("trip/b.txt", b"bb")]);

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        let out = w.output(&peers);

        // ⛔ BOTH sources, in one place — this is what "both visible" means.
        assert_eq!(out.rows.len(), 3, "{:?}", out.rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>());
        assert_eq!(out.folder.files.len(), 1, "the legacy file is at the root");
        assert_eq!(out.folder.files[0].name, "legacy.txt");
        assert_eq!(out.folder.folders.len(), 1, "the person's folder is at the root");

        // ⛔ Addressed by the id, READ by the label — F-1's distinction, as the
        // renderer sees it.
        assert_eq!(out.folder.folders[0].name, id, "the folder is keyed by its label, not its id");
        assert_eq!(out.folder.folders[0].shown(), "Holiday");
        assert_eq!(out.folder_labels, vec![(id.clone(), "Holiday".to_string())]);
        assert_eq!(out.folder.folders[0].file_count(), 2);

        // Walking in: the folder's own file, plus the directory below it.
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        let out = w.output(&peers);
        assert_eq!(out.cwd, id);
        assert_eq!(out.folder.files.len(), 1);
        assert_eq!(out.folder.files[0].name, "notes.md");
        assert_eq!(out.folder.folders.len(), 1, "a directory inside the folder");
        assert_eq!(out.folder.folders[0].name, "trip");
        assert_eq!(out.rows.len(), 3, "navigating changed what the place CONTAINS (AP83)");

        // …and the row's tree path is where its entity actually is.
        let row = &out.folder.files[0];
        assert_eq!(row.file.tree_path(&pid), crate::domain::files::person_files::file_path(&pid, &id, "notes.md"));
        assert_eq!(peers.get_entity(&pid, &row.file.tree_path(&pid)).map(|e| e.entity_type), Some(crate::domain::files::person_files::FILE_TYPE.to_string()));
        // The blob pointer rides the row, because the path is the NAME (F-2) —
        // and it is what *Save to device* and *Offer to peers* need.
        assert_eq!(row.blob_hex, Some(entity_hash::Hash::sha256_over_bytes(b"n").to_hex()));
    }

    /// ⛔ **A folder with nothing in it is a folder** — §4's first configuration,
    /// and the case no row-derived tree can produce. A person who makes a folder
    /// and sees nothing happen concludes the act failed.
    #[tokio::test]
    async fn a_folder_the_person_just_made_is_visible_while_it_is_still_empty() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = seed_person_folder(&peers, &pid, "Notes", &[]);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        let out = w.output(&peers);
        assert!(out.rows.is_empty(), "an empty folder holds no files");
        assert_eq!(out.folder.folders.len(), 1, "…and is still shown");
        assert_eq!(out.folder.folders[0].shown(), "Notes");
        assert_eq!(out.folder.folders[0].name, id);
        // Walking into it resolves, and lands on an empty folder rather than
        // falling back to the root.
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        assert_eq!(w.output(&peers).cwd, id, "an empty folder could not be opened");
    }

    /// ⭐ `B-131` — the person's own acts, through the events the window's
    /// controls send: an inline form (never `prompt()`), then the act.
    fn rows_named(w: &FilesWindow, peers: &Peers) -> Vec<String> {
        w.output(peers).browse.items.iter().map(|i| i.name.clone()).collect()
    }

    #[tokio::test]
    async fn a_folder_made_inside_a_folder_is_a_directory_and_shows_while_empty() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = seed_person_folder(&peers, &pid, "Trip", &[("a.txt", b"a")]);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        w.handle_action(&event(FORM_EVENT, "new-folder"), &peers);
        assert_eq!(w.output(&peers).browse.form, Some(output::Form::NewFolder));
        w.handle_action(&event(NEW_FOLDER_EVENT, "Day 1"), &peers);
        let out = w.output(&peers);
        assert!(out.browse.form.is_none(), "the form closes on submit");
        assert_eq!(rows_named(&w, &peers), vec!["Day 1", "a.txt"], "folders first, and an empty one is shown");
        let day = &out.browse.items[0];
        assert_eq!(day.entry, Some(output::Entry::Dir { folder: id.clone(), rel: "Day 1".into() }));
        w.handle_action(&event(FOLDER_EVENT, &format!("{id}/Day 1")), &peers);
        assert_eq!(w.output(&peers).cwd, format!("{id}/Day 1"), "the empty directory can be opened");
        let crumbs: Vec<String> = w.output(&peers).browse.crumbs.iter().map(|(_, l)| l.clone()).collect();
        assert_eq!(crumbs, vec![crate::i18n::t("files.place_hub", &[]), "Trip".into(), "Day 1".into()]);
    }

    /// ⭐ `B-128` item 2 (HOST-FILES §3): the person sees which apps can open a
    /// file — only on the row it was given for — and takes it back.
    #[tokio::test(flavor = "current_thread")]
    async fn the_person_sees_which_apps_can_open_a_file_and_takes_it_back() {
        use crate::domain::apps::app_fs::{grant_path, Grant, Kind, Mode};
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let trip = seed_person_folder(&peers, &pid, "Trip", &[("a.txt", b"a"), ("b.txt", b"b")]);
        let writer = peers.dispatch_handle(&pid).unwrap();
        let grant = Grant { handle: "h1".into(), folder: trip.clone(), root: "a.txt".into(), kind: Kind::File, mode: Mode::Write, granted_at: 1 };
        writer.put_detached(grant_path(&pid, "pub-gone", "h1"), grant.to_entity().unwrap());
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &trip), &peers);
        let apps = |w: &FilesWindow| w.output(&peers).browse.items.iter().map(|i| (i.name.clone(), i.apps)).collect::<Vec<_>>();
        assert_eq!(apps(&w), [("a.txt".to_string(), 1), ("b.txt".to_string(), 0)], "only the row the app was given");

        let a = output::Entry::File(FileRef::InFolder { folder: trip.clone(), rel: "a.txt".into() });
        w.handle_action(&event(FORM_EVENT, &format!("access|{}", a.encode())), &peers);
        let access = w.output(&peers).browse.access;
        assert_eq!(access.len(), 1);
        assert!(access[0].edit, "a write grant reads *can change it*");
        assert_eq!(access[0].app, crate::i18n::t("files.access_unknown_app", &[]), "an uninstalled app is said so, not by its key");

        w.handle_action(&event(TAKE_BACK_EVENT, &access[0].key), &peers);
        assert!(crate::domain::apps::workspace::WorkStore::get(&writer, &grant_path(&pid, "pub-gone", "h1")).is_none(), "the grant is gone at once");
        assert!(w.output(&peers).browse.access.is_empty());
        assert!(matches!(w.output(&peers).notice, Some(FilesNotice::Info(_))));
        assert_eq!(apps(&w), [("a.txt".to_string(), 0), ("b.txt".to_string(), 0)]);
    }

    #[tokio::test]
    async fn rename_move_and_delete_act_on_the_persons_files_and_refuse_a_clash() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let trip = seed_person_folder(&peers, &pid, "Trip", &[("a.txt", b"a"), ("b.txt", b"b")]);
        let work = seed_person_folder(&peers, &pid, "Work", &[]);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &trip), &peers);
        let a = output::Entry::File(FileRef::InFolder { folder: trip.clone(), rel: "a.txt".into() });

        // Rename onto a name that is taken: refused, named, nothing moved.
        w.handle_action(&event(FORM_EVENT, &format!("rename|{}", a.encode())), &peers);
        w.handle_action(&event(RENAME_EVENT, "b.txt"), &peers);
        assert!(matches!(w.output(&peers).notice, Some(FilesNotice::Error(_))));
        assert_eq!(rows_named(&w, &peers), vec!["a.txt", "b.txt"]);
        // A free name: renamed.
        w.handle_action(&event(FORM_EVENT, &format!("rename|{}", a.encode())), &peers);
        w.handle_action(&event(RENAME_EVENT, "notes.txt"), &peers);
        assert_eq!(rows_named(&w, &peers), vec!["b.txt", "notes.txt"]);

        // Move into another folder: pick up, walk there, put down.
        let notes = output::Entry::File(FileRef::InFolder { folder: trip.clone(), rel: "notes.txt".into() });
        w.handle_action(&event(MOVE_EVENT, &format!("start|{}", notes.encode())), &peers);
        assert!(!w.output(&peers).browse.can_drop_here, "not back where it already is");
        w.handle_action(&event(FOLDER_EVENT, &work), &peers);
        assert!(w.output(&peers).browse.can_drop_here);
        w.handle_action(&event(MOVE_EVENT, "here"), &peers);
        assert_eq!(rows_named(&w, &peers), vec!["notes.txt"]);
        assert!(w.output(&peers).browse.moving.is_none());

        // Delete, through the confirm.
        let moved = output::Entry::File(FileRef::InFolder { folder: work.clone(), rel: "notes.txt".into() });
        w.handle_action(&event(FORM_EVENT, &format!("delete|{}", moved.encode())), &peers);
        assert!(matches!(w.output(&peers).browse.form, Some(output::Form::Delete { .. })));
        w.handle_action(&event(DELETE_EVENT, &moved.encode()), &peers);
        assert!(rows_named(&w, &peers).is_empty());

        // A whole folder, from the top.
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        w.handle_action(&event(DELETE_EVENT, &output::Entry::Folder { id: trip.clone() }.encode()), &peers);
        assert_eq!(rows_named(&w, &peers), vec!["Work"]);
    }

    #[tokio::test]
    async fn search_finds_by_name_and_kind_across_every_folder_and_says_where() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        seed_person_folder(&peers, &pid, "Trip", &[("day1/beach.jpg", b"j"), ("notes.md", b"n")]);
        seed_person_folder(&peers, &pid, "Work", &[("Beach plan.docx", b"d")]);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(SEARCH_EVENT, "beach"), &peers);
        let out = w.output(&peers);
        let found: Vec<(String, Option<String>)> =
            out.browse.items.iter().map(|i| (i.name.clone(), i.detail.clone())).collect();
        assert_eq!(found.len(), 2, "{found:?}");
        let jpg = found.iter().find(|(n, _)| n == "beach.jpg").expect("found in a sub-directory");
        assert_eq!(jpg.1.as_deref(), Some(crate::i18n::t("files.found_in", &[("where", "Trip/day1")]).as_str()));
        w.handle_action(&event(FIND_EVENT, "pictures"), &peers);
        assert_eq!(rows_named(&w, &peers), vec!["beach.jpg"]);
        // Opening a folder ends the search.
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        assert!(w.output(&peers).browse.search.is_empty() && w.output(&peers).browse.find.is_none());
    }

    #[tokio::test]
    async fn an_uploaded_folder_keeps_its_structure_and_a_folder_downloads_as_its_own_tree() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let trip = seed_person_folder(&peers, &pid, "Trip", &[("day1/a.jpg", b"a"), ("day1/b.jpg", b"b"), ("notes.md", b"n")]);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &trip), &peers);
        assert_eq!(
            w.add_target(&peers, "camera/2026/x.jpg"),
            AddTarget::Folder { folder: trip.clone(), rel: "camera/2026/x.jpg".into() },
            "a folder upload's paths are kept, under the folder being shown"
        );
        assert_eq!(
            w.add_target(&peers, "../../etc/passwd"),
            AddTarget::Folder { folder: trip.clone(), rel: "passwd".into() },
            "a path that is not a clean relative path is reduced to its name"
        );
        let mut names: Vec<String> =
            w.export_folder_plan(&peers, Place::MyFiles, &format!("{trip}/day1")).into_iter().map(|(p, _, _)| p).collect();
        names.sort();
        assert_eq!(names, vec!["a.jpg", "b.jpg"], "only what is under the folder, named inside it");
        let whole = w.export_folder_plan(&peers, Place::MyFiles, &trip).len();
        assert_eq!(whole, 3);
    }

    /// ⭐⭐ **Where a picked file lands — the behavioural claim of step 2.**
    /// Inside one of the person's folders it is *placed* in that folder (F-9),
    /// keeping the directory walked into; anywhere else it falls to the legacy
    /// flat store. Pure, so it is checked on native where the dispatch is not.
    #[tokio::test]
    async fn a_picked_file_lands_in_the_folder_you_are_looking_at_and_otherwise_in_the_root_folder() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = seed_person_folder(&peers, &pid, "Holiday", &[("trip/b.txt", b"bb")]);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);

        // ⭐ `S-2`: at the top of My files with no root yet, the root is made on
        // the way — never the legacy store.
        assert_eq!(w.add_target(&peers, "photo.jpg"), AddTarget::NewRoot { rel: "photo.jpg".into() });

        // In the folder: placed in it.
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        assert_eq!(w.add_target(&peers, "photo.jpg"), AddTarget::Folder { folder: id.clone(), rel: "photo.jpg".into() });

        // Deeper: the directory the person walked into is kept.
        w.handle_action(&event(FOLDER_EVENT, &format!("{id}/trip")), &peers);
        assert_eq!(
            w.add_target(&peers, "photo.jpg"),
            AddTarget::Folder { folder: id.clone(), rel: "trip/photo.jpg".into() }
        );
        // A browser hands over whatever the OS called it; the name is the LAST
        // segment, never a path (`user_files::clean_name`, F-2).
        assert_eq!(
            w.add_target(&peers, "C:\\Users\\me\\photo.jpg"),
            AddTarget::Folder { folder: id.clone(), rel: "trip/photo.jpg".into() }
        );

        // With a root: the top of My files IS the root folder, and a directory
        // in it is walked into by the path a person sees.
        let root = seed_person_folder(&peers, &pid, "Files Hub", &[("scans/a.pdf", b"aa")]);
        seed_root_pointer(&peers, &pid, &root);
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        assert_eq!(w.add_target(&peers, "notes.txt"), AddTarget::Folder { folder: root.clone(), rel: "notes.txt".into() });
        w.handle_action(&event(FOLDER_EVENT, "scans"), &peers);
        assert_eq!(
            w.add_target(&peers, "b.pdf"),
            AddTarget::Folder { folder: root.clone(), rel: "scans/b.pdf".into() }
        );

        // ⛔ And a place that is NOT My files never places into a folder by its
        // `cwd`, even at a path that looks like one — it lands at the root.
        w.handle_action(&event(PLACE_EVENT, Place::Workspace.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        assert_eq!(
            w.add_target(&peers, "photo.jpg"),
            AddTarget::Folder { folder: root.clone(), rel: "photo.jpg".into() },
            "a non-id segment resolved as a folder"
        );
    }

    /// ⭐⭐ **A directory picked at the top of the Files Hub is a folder of its
    /// own** (11-30): the operator's *Pictures* became one more directory of the
    /// hub, and the only share it had was the whole hub's.
    #[tokio::test]
    async fn an_older_directory_at_the_hubs_top_becomes_a_folder_of_its_own_on_request() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let root = seed_person_folder(&peers, &pid, "Files Hub", &[("Pictures/a.jpg", b"aa"), ("Pictures/2024/b.jpg", b"bb"), ("notes.md", b"nn")]);
        seed_root_pointer(&peers, &pid, &root);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        let rels = |id: &str| {
            let mut r: Vec<String> = crate::domain::files::person_files::read_folder(&peers, &pid, id).files.into_iter().map(|f| f.rel).collect();
            r.sort();
            r
        };
        let pictures = || {
            crate::domain::files::person_files::list_folders(&peers, &pid)
                .into_iter()
                .find(|f| f.label.as_deref() == Some("Pictures") && f.id != root)
                .map(|f| f.id)
        };

        // Not at the top of the hub, or not a top directory: nothing happens.
        w.handle_action(&event(LIFT_EVENT, &output::Entry::Dir { folder: root.clone(), rel: "Pictures/2024".into() }.encode()), &peers);
        crate::adapters::entity::dispatch_handle::delay_ms(100).await;
        assert_eq!(pictures(), None, "a nested directory is not lifted");

        w.handle_action(&event(LIFT_EVENT, &output::Entry::Dir { folder: root.clone(), rel: "Pictures".into() }.encode()), &peers);
        let mut lifted = None;
        for _ in 0..100 {
            if let Some(id) = pictures().filter(|id| rels(id).len() == 2) {
                lifted = Some(id);
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let id = lifted.unwrap_or_else(|| panic!("no Pictures folder with both files; root holds {:?}", rels(&root)));
        assert_eq!(rels(&id), ["2024/b.jpg", "a.jpg"], "its files at the new folder's top, the structure kept");
        assert_eq!(rels(&root), ["notes.md"], "nothing left where it was");
        assert!(
            matches!(w.notice.borrow().clone(), Some(FilesNotice::Info(said)) if said.contains("isn\u{2019}t shared with anyone")),
            "the notice says the new folder is shared with nobody: {:?}",
            w.notice.borrow()
        );
    }

    #[tokio::test]
    async fn a_directory_picked_at_the_top_of_the_hub_is_a_folder_of_its_own() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);

        // No root yet: the directory is a new folder, a loose file makes the root.
        assert_eq!(
            w.add_target(&peers, "Pictures/2024/a.jpg"),
            AddTarget::NewFolder { label: "Pictures".into(), rel: "2024/a.jpg".into() }
        );
        assert_eq!(w.add_target(&peers, "a.jpg"), AddTarget::NewRoot { rel: "a.jpg".into() });

        // With a root, at its top: the same.
        let root = seed_person_folder(&peers, &pid, "Files Hub", &[("scans/a.pdf", b"aa")]);
        seed_root_pointer(&peers, &pid, &root);
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        assert_eq!(
            w.add_target(&peers, "Pictures/a.jpg"),
            AddTarget::NewFolder { label: "Pictures".into(), rel: "a.jpg".into() }
        );
        assert_eq!(w.add_target(&peers, "a.jpg"), AddTarget::Folder { folder: root.clone(), rel: "a.jpg".into() });
        // A folder already called that takes it — a second pick is not a twin.
        let pictures = seed_person_folder(&peers, &pid, "Pictures", &[]);
        assert_eq!(
            w.add_target(&peers, "Pictures/b.jpg"),
            AddTarget::Folder { folder: pictures.clone(), rel: "b.jpg".into() }
        );
        // …and so does a directory the hub already has: an older upload is
        // added to, not shown twice.
        assert_eq!(
            w.add_target(&peers, "scans/b.pdf"),
            AddTarget::Folder { folder: root.clone(), rel: "scans/b.pdf".into() }
        );
        // Inside a folder, a picked directory stays a directory of it.
        w.handle_action(&event(FOLDER_EVENT, &pictures), &peers);
        assert_eq!(
            w.add_target(&peers, "Trip/c.jpg"),
            AddTarget::Folder { folder: pictures.clone(), rel: "Trip/c.jpg".into() }
        );
    }

    /// ⭐⭐ **The sharing panel says what it shares, offers nothing below a
    /// folder's top, and asks before sharing the whole Files Hub** (11-30).
    #[tokio::test]
    async fn sharing_names_its_folder_and_the_whole_hub_is_asked_first() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let root = seed_person_folder(&peers, &pid, "Files Hub", &[("Pictures/a.jpg", b"aa"), ("b.txt", b"bb")]);
        seed_root_pointer(&peers, &pid, &root);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);

        let s = w.output(&peers).folder_sharing.expect("the hub's panel");
        assert!(s.is_root);
        assert_eq!((s.label.as_str(), s.files, s.within.as_str()), ("Files Hub", 2, ""));

        // An invitation at the top of the hub is held for a yes, not sent.
        w.handle_action(&event(SHARE_ROLE_EVENT, "edit"), &peers);
        w.handle_action(&event(SHARE_FOLDER_EVENT, "add-edit|2KPeerB"), &peers);
        assert_eq!(w.share_confirm.borrow().as_deref(), Some("add-edit|2KPeerB"));
        let s = w.output(&peers).folder_sharing.unwrap();
        assert_eq!(s.confirm.as_ref().map(|(_, edit)| *edit), Some(true), "the question carries the role");
        assert!(w.share_edit.get(), "the invitation's role waits with it");
        w.handle_action(&event(SHARE_FOLDER_EVENT, "cancel"), &peers);
        assert!(w.share_confirm.borrow().is_none());
        assert!(w.output(&peers).folder_sharing.unwrap().confirm.is_none());
        // Navigating away drops a question nobody answered.
        w.handle_action(&event(SHARE_FOLDER_EVENT, "add|2KPeerB"), &peers);
        w.handle_action(&event(FOLDER_EVENT, "Pictures"), &peers);
        assert!(w.share_confirm.borrow().is_none());

        // Below the top: the panel names the folder sharing is set on.
        let s = w.output(&peers).folder_sharing.unwrap();
        assert_eq!((s.label.as_str(), s.within.as_str()), ("Files Hub", "Pictures"));
        assert!(w.output(&peers).kept.is_none());

        // A folder of its own shares without the question.
        let trip = seed_person_folder(&peers, &pid, "Trip", &[]);
        w.handle_action(&event(FOLDER_EVENT, &trip), &peers);
        let s = w.output(&peers).folder_sharing.unwrap();
        assert!(!s.is_root);
        w.handle_action(&event(SHARE_FOLDER_EVENT, "add|2KPeerB"), &peers);
        assert!(w.share_confirm.borrow().is_none(), "a folder of its own is not asked about");
    }

    fn seed_root_pointer(peers: &Peers, pid: &str, root: &str) {
        peers.seed_write(
            pid,
            crate::domain::files::person_files::root_pointer_path(pid),
            crate::domain::files::person_files::root_pointer_entity_for_test(root),
        );
    }

    /// ⭐ `S-2`, as a person sees it: the root folder's files are at the TOP of
    /// My files, its directories are top-level folders, the folder itself is
    /// not a row, and the other folders and the legacy flat files sit beside.
    #[tokio::test]
    async fn the_root_folders_files_are_the_top_of_my_files() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let holiday = seed_person_folder(&peers, &pid, "Holiday", &[("b.txt", b"bb")]);
        let root = seed_person_folder(&peers, &pid, "Files Hub", &[("notes.txt", b"n"), ("scans/a.pdf", b"aa")]);
        seed_root_pointer(&peers, &pid, &root);
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);

        let out = w.output(&peers);
        let files: Vec<&str> = out.folder.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(files, ["notes.txt"], "the root's own file is at the top");
        let folders: Vec<(&str, &str)> = out.folder.folders.iter().map(|f| (f.path.as_str(), f.shown())).collect();
        assert!(folders.contains(&("scans", "scans")), "the root's directory is a top-level folder: {folders:?}");
        assert!(folders.contains(&(holiday.as_str(), "Holiday")), "another folder sits beside: {folders:?}");
        assert!(!folders.iter().any(|(p, _)| *p == root), "the root folder is not a row of its own: {folders:?}");

        // Walking into the root's directory, by the path a person sees.
        w.handle_action(&event(FOLDER_EVENT, "scans"), &peers);
        let out = w.output(&peers);
        assert_eq!(out.cwd, "scans");
        assert_eq!(out.folder.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.pdf"]);
    }

    /// ⛔ **F-8, through the window**: an entity of another type inside one of
    /// the person's folders is reported as unreadable and the rest of the
    /// listing survives. A person cannot tell an empty folder from a folder
    /// whose listing failed, so the report is the product behaviour, not a log
    /// line.
    #[tokio::test]
    async fn a_row_that_does_not_decode_is_reported_and_the_folder_still_lists() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = seed_person_folder(&peers, &pid, "Work", &[("notes.md", b"n")]);
        peers.seed_write(
            &pid,
            crate::domain::files::person_files::file_path(&pid, &id, "mystery"),
            Entity::new("app/something-else", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap(),
        );

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        // At the root of the place there is nothing to report ABOUT — the report
        // belongs to the folder a person is looking into.
        assert!(w.output(&peers).unreadable.is_empty());

        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        let out = w.output(&peers);
        assert_eq!(out.folder.files.len(), 1, "one bad row took the listing with it");
        assert_eq!(out.folder.files[0].name, "notes.md");
        assert_eq!(out.unreadable.len(), 1);
        assert_eq!(out.unreadable[0].0, "mystery");
    }

    /// ⭐ **`B-328` step 1b — a link is drawn, at its level, and never
    /// followed** (FILES A14-1, `DESIGN-2026-12-10-h` D6). Every reader lists
    /// links since step 1; this is the row a person sees. A directory holding
    /// only a link is reachable, as an empty one is (`B-131`).
    ///
    /// **Falsify:** drop the `browse.items.extend` in `output` and no link row
    /// is drawn; drop the `link_dirs` chain and `bin` cannot be opened; drop
    /// the `link_rels` count and `bin` says 0 items.
    #[tokio::test]
    async fn a_link_is_a_row_at_its_level_with_its_target_and_no_open() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = seed_person_folder(&peers, &pid, "Work", &[("notes.md", b"n")]);
        let link = |target: &[u8]| {
            Entity::new(
                crate::domain::files::person_files::BUNDLE_LINK_TYPE,
                entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
                    entity_ecf::text("target"),
                    entity_ecf::bytes(target.to_vec()),
                )])),
            )
            .unwrap()
        };
        let path = |rel: &str| crate::domain::files::person_files::file_path(&pid, &id, rel);
        peers.seed_write(&pid, path("latest"), link(b"notes.md\xff"));
        peers.seed_write(&pid, path("bin/current"), link(b"../notes.md"));

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        let count = |w: &FilesWindow, name: &str| w.output(&peers).browse.items.iter().find(|i| i.name == name).and_then(|i| i.count);
        assert_eq!(count(&w, "Work"), Some(3), "AP83: a folder's row counts what opening it shows, links too");
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        let out = w.output(&peers);
        assert!(out.unreadable.is_empty(), "a link is not an unreadable row: {:?}", out.unreadable);
        assert_eq!(count(&w, "bin"), Some(1), "a directory holding only a link is not 0 items");
        assert_eq!(out.folder_sharing.as_ref().map(|s| s.files), Some(3), "a share hands over the links too");
        assert_eq!(rows_named(&w, &peers), ["bin", "notes.md", "latest"], "folders, files, then the level's links");
        let latest = out.browse.items.iter().find(|i| i.name == "latest").unwrap();
        assert_eq!(latest.link.as_deref(), Some("notes.md\u{FFFD}"), "the target as written, lossy");
        assert!(latest.detail.as_deref().is_some_and(|d| d.contains("notes.md")), "{:?}", latest.detail);
        assert!(latest.entry.is_none() && latest.row.is_none() && latest.open_path.is_none(), "a link is never followed");

        let bin = out.browse.items.iter().find(|i| i.name == "bin").and_then(|i| i.open_path.clone()).expect("bin opens");
        w.handle_action(&event(FOLDER_EVENT, &bin), &peers);
        assert_eq!(rows_named(&w, &peers), ["current"], "the sub-folder's link, and only it");

        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        w.handle_action(&event(SEARCH_EVENT, "latest"), &peers);
        assert!(w.output(&peers).browse.items.iter().all(|i| i.link.is_none()), "a search finds files");
    }

    /// An export of *My files* holds the person's directory structure, under the
    /// path each file is bound at — not a flattened set of names.
    #[tokio::test]
    async fn an_export_of_my_files_keeps_the_path_each_file_is_bound_at() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        seed_person_folder(&peers, &pid, "Holiday", &[("trip/b.txt", b"bb")]);
        let w = FilesWindow::new(1, pid.clone());
        let plan = w.export_plan(&peers, Place::MyFiles);
        assert_eq!(plan.len(), 1, "{plan:?}");
        assert_eq!(plan[0].0, "trip/b.txt");
        assert!(
            matches!(&plan[0].2, ExportSource::InFolder { .. }),
            "{:?}",
            plan[0].2
        );
    }

    /// ⭐⭐⭐ **`B-9`'s RULE AS A PRODUCT ACT, AND THE ONE FAILURE THAT WOULD BE
    /// SILENT: an unreadable read is NOT an empty audience.**
    ///
    /// One folder is one share record, so adding a person is a read-modify-write
    /// over an audience list. If the awaited read errors and the write proceeds
    /// from *nobody*, the folder is **silently un-shared with everyone already
    /// on the list** — and nothing reports it, because the row is still there,
    /// still looks shared, and names one peer.
    #[tokio::test]
    #[allow(non_snake_case)] // the capitals are the emphasis the test name is read for
    async fn sharing_a_folder_appends_to_the_audience_and_an_UNREADABLE_read_writes_nothing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let id = seed_person_folder(&peers, &pid, "Holiday", &[("a.txt", b"a")]);
        let share_path = |share: &crate::domain::share::Share| {
            app_paths::share_path(APP_ID, &pid, &share.id())
        };
        let read_back = || {
            crate::domain::share::read_own_shares(&peers, &pid)
                .into_iter()
                .find(|s| matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if p.contains(&id)))
        };

        // Nobody, to start — and the surface says so about THIS device rather
        // than about everybody else.
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        let sharing = w.output(&peers).folder_sharing.expect("inside a folder");
        assert_eq!(sharing.folder_id, id);
        assert!(sharing.shared_with.is_empty());

        // Share with A.
        let said = apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerA", Ok(None), 10).await;
        assert!(matches!(said, FilesNotice::Info(_)), "{said:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let share = read_back().expect("the folder's share row");
        assert_eq!(share.grantees(), vec!["2KPeerA"]);
        assert_eq!(share.title, "Holiday", "the folder's own label travels as the title (F-1)");

        // ⛔ Share with B — reading the CURRENT row first, which is what keeps A.
        let current = peers.get_entity(&pid, &share_path(&share));
        let said = apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerB", Ok(current.clone()), 11).await;
        assert!(matches!(said, FilesNotice::Info(_)), "{said:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(read_back().unwrap().grantees(), vec!["2KPeerA", "2KPeerB"], "the audience is authored order");

        // ⛔⛔ **THE FAILURE THAT MUST NOT HAPPEN.** An errored read writes
        // nothing at all — not an audience of one, and not an empty one.
        let before = read_back().unwrap();
        let said = apply_folder_share(
            &writer, &pid, &id, "Holiday", "add", "2KPeerC",
            Err("the mirror has not seeded".into()), 12,
        ).await;
        assert!(matches!(said, FilesNotice::Error(_)), "an unreadable read reported success: {said:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(
            read_back().unwrap().grantees(),
            before.grantees(),
            "an errored read un-shared the folder with everyone already on it"
        );

        // …and so does an entity of another type at our own share path.
        let foreign = Entity::new("app/something-else", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        let said = apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerC", Ok(Some(foreign)), 13).await;
        assert!(matches!(said, FilesNotice::Error(_)), "{said:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(read_back().unwrap().grantees(), before.grantees());

        // Adding the same peer twice is one member — `policy_entries` keys by
        // grantee and a duplicate says nothing new.
        let current = peers.get_entity(&pid, &share_path(&before));
        apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerA", Ok(current), 14).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(read_back().unwrap().grantees(), vec!["2KPeerA", "2KPeerB"]);
    }

    /// ⛔ `B-193` R3: two adds at once. This one read `[A]`; another tab adds C
    /// between that read and this write. Neither grantee is dropped.
    #[tokio::test]
    async fn two_adds_at_once_keep_both_members() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let id = seed_person_folder(&peers, &pid, "Holiday", &[]);
        apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerA", Ok(None), 10).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let path = app_paths::share_path(APP_ID, &pid, &folder_share_id(&pid, &id, "Holiday"));
        let read = peers.get_entity(&pid, &path);

        let (other, theirs) = (writer.clone(), read.clone().unwrap());
        let (p, q) = (pid.clone(), id.clone());
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |at| {
            let with_c = crate::domain::share::decode_share(&theirs, &p).unwrap().with_member("2KPeerC", 11).unwrap();
            let _ = &q;
            other.put_detached(at.to_string(), crate::domain::share::share_entity(&with_c).unwrap());
        });
        let said = apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerB", Ok(read), 12).await;
        assert!(raced.fired(), "the write was never raced");
        assert!(matches!(said, FilesNotice::Info(_)), "{said:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let share = crate::domain::share::decode_share(&peers.get_entity(&pid, &path).unwrap(), &pid).unwrap();
        assert_eq!(share.grantees(), vec!["2KPeerA", "2KPeerC", "2KPeerB"], "a member added at the same time was dropped");
    }

    /// ⭐ **Stopping with the last person WITHDRAWS the row** rather than leaving
    /// a share with nobody on it — `Audience::is_self_only` is legitimate and is
    /// the wrong state to land in from *stop sharing*. And the grant that
    /// follows is the reconcile's: a key whose last share went gets an **empty**
    /// entry, which is what revocation consists of.
    /// ⭐⭐ **A role is one person's** (11-29 (b)): invite one to edit and one to
    /// view, move one, and the other never moves; the member records — who this
    /// peer pulls the folder from — follow each person's role, and the panel
    /// shows each row's own.
    /// ⛔ *Can edit* picked for one invitation is not the next one's default —
    /// neither after it is sent nor in another folder. Red with either reset
    /// removed (the 11-29 review: every later invitation started at *Can edit*).
    #[test]
    fn an_invitations_role_is_for_that_invitation_alone() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(SHARE_ROLE_EVENT, "edit"), &peers);
        assert!(w.share_edit.get());
        w.handle_action(&event(SHARE_FOLDER_EVENT, "add-edit|pB"), &peers);
        assert!(!w.share_edit.get(), "sent: the next invitation is Can view");
        w.handle_action(&event(SHARE_ROLE_EVENT, "edit"), &peers);
        w.handle_action(&event(FOLDER_EVENT, &format!("/{pid}/files/other")), &peers);
        assert!(!w.share_edit.get(), "another folder: Can view");
        w.handle_action(&event(SHARE_ROLE_EVENT, "edit"), &peers);
        w.handle_action(&event(SHARE_FOLDER_EVENT, "edit|pB"), &peers);
        assert!(w.share_edit.get(), "a row's role change is not an invitation");
    }

    /// ⛔ *view* on a member is a NARROWING: told as the role, never as
    /// *access ended* (`save_ack::ack_line` gates the sentences). Red with
    /// `"view"` back among the withdrawals.
    #[test]
    fn each_share_verb_has_the_effect_it_is_told_as() {
        use crate::shell::monitor::save_ack::ShareEffect;
        for (verb, want) in [
            ("drop", ShareEffect::Withdraw),
            ("view", ShareEffect::Narrow),
            ("edit", ShareEffect::Grant),
            ("add", ShareEffect::Grant),
            ("add-edit", ShareEffect::Grant),
        ] {
            let (keys, effect) = folder_share_effect(verb, "pB");
            assert_eq!(effect, want, "{verb}");
            assert_eq!(keys, [crate::domain::share::policy_key_for("pB")], "{verb}: one member's key");
        }
    }

    #[tokio::test]
    async fn a_role_moves_one_person_and_their_member_record_follows() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let id = seed_person_folder(&peers, &pid, "Work", &[]);
        let find = || {
            crate::domain::share::read_own_shares(&peers, &pid)
                .into_iter()
                .find(|s| matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if p.contains(&id)))
        };
        let member = |remote: &str| peers.get_entity(&pid, &entity_sdk_files::members::member_path(&pid, &id, remote)).is_some();
        let settle = || tokio::time::sleep(std::time::Duration::from_millis(20));

        apply_folder_share(&writer, &pid, &id, "Work", "add-edit", "2KPeerA", Ok(None), 10).await;
        settle().await;
        let path = app_paths::share_path(APP_ID, &pid, &find().expect("a share").id());
        apply_folder_share(&writer, &pid, &id, "Work", "add", "2KPeerB", Ok(peers.get_entity(&pid, &path)), 11).await;
        settle().await;
        let share = find().unwrap();
        assert!(share.versions_for("2KPeerA") && !share.versions_for("2KPeerB"), "invited with their roles: {share:?}");
        assert!(member("2KPeerA") && !member("2KPeerB"), "only the editor is pulled from");

        let said = apply_folder_share(&writer, &pid, &id, "Work", "edit", "2KPeerB", Ok(peers.get_entity(&pid, &path)), 12).await;
        assert!(matches!(&said, FilesNotice::Info(m) if *m == crate::i18n::t("files.role_edit_set", &[("name", "Work")])), "{said:?}");
        settle().await;
        apply_folder_share(&writer, &pid, &id, "Work", "view", "2KPeerA", Ok(peers.get_entity(&pid, &path)), 13).await;
        settle().await;
        let share = find().unwrap();
        assert!(!share.versions_for("2KPeerA") && share.versions_for("2KPeerB"), "each moved alone: {share:?}");
        assert!(!member("2KPeerA") && member("2KPeerB"), "the member records followed");

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        let roles: Vec<(String, bool)> =
            w.output(&peers).folder_sharing.expect("inside").shared_with.into_iter().map(|p| (p.peer, p.can_edit)).collect();
        assert_eq!(roles, vec![("2KPeerA".to_string(), false), ("2KPeerB".to_string(), true)]);

        // A role for someone not on it is refused, and writes nothing.
        let said = apply_folder_share(&writer, &pid, &id, "Work", "edit", "2KPeerZ", Ok(peers.get_entity(&pid, &path)), 14).await;
        assert!(matches!(said, FilesNotice::Error(_)), "{said:?}");
    }

    /// ⭐ **Whoever shared a folder with you is not someone you shared it with**
    /// (11-29). Joining writes our share back to them, which is how two-way
    /// sync works; the panel used to list them as *Can edit* with a role picker
    /// and *Stop sharing*. Now they are *shared by*, offered no role, and the
    /// card's act is *Leave*. ⛔ The control: a folder made here has no
    /// *shared by*, and its act is *Stop sharing*.
    #[tokio::test]
    async fn the_person_who_shared_a_folder_with_you_is_shown_as_its_sharer() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        // The product's order: the join comes first, and the folder arrives here on
        // the first sync. (A folder already here when it is joined keeps the origin
        // it has: `joining_a_folder_already_held_here_keeps_its_origin`.)
        let theirs = crate::domain::files::person_files::mint_folder_id();
        let shared = crate::domain::files::person_files::SharedFolder {
            owner: "2KAna".into(),
            folder_id: theirs.clone(),
            label: "Trip".into(),
            versions: true,
            unsettled: false,
        };
        entity_sdk_files::members::join(&dispatch, &shared).await.expect("joined");
        peers.seed_write(
            &pid,
            crate::domain::files::person_files::folder_record_path(&pid, &theirs),
            crate::domain::files::person_files::Folder::labelled("Trip").to_entity().unwrap(),
        );
        let ours = seed_person_folder(&peers, &pid, "Work", &[]);
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        apply_folder_share(&writer, &pid, &ours, "Work", "add-edit", "2KPeerA", Ok(None), 10).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &theirs), &peers);
        let out = w.output(&peers);
        let sharing = out.folder_sharing.expect("inside");
        assert_eq!(sharing.shared_by.as_ref().map(|(p, _)| p.as_str()), Some("2KAna"));
        assert!(sharing.shared_with.iter().all(|p| p.peer != "2KAna"), "the sharer is offered a role: {:?}", sharing.shared_with);
        assert!(sharing.candidates.iter().all(|(p, _)| p != "2KAna"), "the sharer is offered as someone to share with");
        assert!(!out.kept.expect("synced").made_here, "a joined folder offers Stop sharing, not Leave");

        w.handle_action(&event(FOLDER_EVENT, &ours), &peers);
        let out = w.output(&peers);
        assert_eq!(out.folder_sharing.expect("inside").shared_by, None, "a folder made here has a sharer");
        assert!(out.kept.expect("synced").made_here, "a folder made here offers Leave");
    }

    /// ⭐ **`B-372`: a file with an open conflict links to it from its row** (operator, 12-12 (b)).
    /// Both members' merges can bind the same side, so the person whose own edit was displaced
    /// sees the other side's bytes on the row; the row now says why, and its press opens the
    /// folder's top with that conflict being compared. ⛔ The control: a file in the same folder
    /// with no conflict has no link, and none is drawn for a folder nobody syncs.
    #[tokio::test]
    async fn a_file_with_an_open_conflict_links_to_it_from_its_row() {
        use entity_ecf::{bytes, text, to_ecf, Value};
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let folder = seed_person_folder(&peers, &pid, "Work", &[("notes.txt", b"ours"), ("docs/plan.md", b"p"), ("other.txt", b"o")]);
        let alone = seed_person_folder(&peers, &pid, "Alone", &[("notes.txt", b"x")]);
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        apply_folder_share(&writer, &pid, &folder, "Work", "add-edit", "2KPeerA", Ok(None), 10).await;
        let h = |s: &str| entity_hash::Hash::sha256_over_bytes(s.as_bytes());
        // REVISION 4.0 §2.2's record: the frontier's writes and the one shown.
        let conflict = |path: &str| {
            entity_sdk::RevisionConflictRecord {
                path: path.to_string(),
                frontier: vec![(h("vl"), Some(h("mine"))), (h("vr"), Some(h("theirs")))],
                shown: Some(h("mine")),
            }
            .to_entity()
            .unwrap()
        };
        for (f, path) in [(&folder, "notes.txt"), (&folder, "docs/plan.md"), (&alone, "notes.txt")] {
            let at = format!("{}{path}", crate::domain::files::folder_sync::conflicts_prefix(&pid, f));
            peers.seed_write(&pid, at, conflict(path));
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &folder), &peers);
        let out = w.output(&peers);
        let linked = |out: &output::FilesOutput, name: &str| out.browse.items.iter().find(|i| i.name == name).map(|i| i.conflict);
        assert_eq!(linked(&out, "notes.txt"), Some(true), "the conflicted file links to its conflict");
        assert_eq!(linked(&out, "other.txt"), Some(false), "a file with no conflict links to none");

        // Below the top, the row still links, and its press goes to the top with the comparison open.
        w.handle_action(&event(FOLDER_EVENT, &format!("{folder}/docs")), &peers);
        let out = w.output(&peers);
        assert_eq!(linked(&out, "plan.md"), Some(true), "a conflicted file below the top links too");
        assert!(out.kept.is_none(), "the conflict card is at the folder's top, not here");
        w.handle_action(&event(shared::ROW_CONFLICT_EVENT, &format!("{folder}|docs/plan.md")), &peers);
        let out = w.output(&peers);
        let kept = out.kept.expect("the press opens the folder's top");
        assert_eq!(kept.compare.map(|c| c.path), Some("docs/plan.md".to_string()), "with that conflict compared");

        // A folder this peer syncs with nobody: its leftover conflict record draws no link.
        w.handle_action(&event(FOLDER_EVENT, &alone), &peers);
        assert_eq!(linked(&w.output(&peers), "notes.txt"), Some(false), "a folder nobody syncs links to nothing");
    }

    #[tokio::test]
    async fn stopping_with_the_last_person_withdraws_the_whole_row() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let id = seed_person_folder(&peers, &pid, "Work", &[]);
        let find = || {
            crate::domain::share::read_own_shares(&peers, &pid)
                .into_iter()
                .find(|s| matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if p.contains(&id)))
        };

        apply_folder_share(&writer, &pid, &id, "Work", "add", "2KPeerA", Ok(None), 10).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let one = find().expect("a share");
        let path = app_paths::share_path(APP_ID, &pid, &one.id());
        apply_folder_share(&writer, &pid, &id, "Work", "add", "2KPeerB", Ok(peers.get_entity(&pid, &path)), 11).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        // Drop one: the row stays, with the other person on it.
        apply_folder_share(&writer, &pid, &id, "Work", "drop", "2KPeerA", Ok(peers.get_entity(&pid, &path)), 12).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(find().unwrap().grantees(), vec!["2KPeerB"]);

        // Drop the last: the row goes.
        let said = apply_folder_share(&writer, &pid, &id, "Work", "drop", "2KPeerB", Ok(peers.get_entity(&pid, &path)), 13).await;
        assert!(matches!(said, FilesNotice::Info(_)), "{said:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(find().is_none(), "a share with nobody on it was left behind");
    }

    /// ⛔ **The picker never offers somebody who is already on the list**, and
    /// the two lists are derived by difference rather than filtered at the
    /// renderer — so *share with* and *stop sharing* cannot both name one peer.
    /// ⭐ *Shared with me* asks the same population the share picker offers,
    /// replaces the place while it shows, and a place press leaves it.
    /// ⭐ Two folders labelled alike, one of them synced with someone: both are
    /// listed, told apart, and only the synced one says who it is shared with
    /// (`DESIGN-2026-11-29-a` §7, the operator's second concern).
    #[tokio::test]
    async fn a_synced_folder_says_who_it_is_shared_with_and_its_namesake_does_not() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mine = seed_person_folder(&peers, &pid, "Notes", &[("a.md", b"mine")]);
        let theirs = seed_person_folder(&peers, &pid, "Notes", &[("b.md", b"theirs")]);
        peers.seed_write(
            &pid,
            entity_sdk_files::members::member_path(&pid, &theirs, "2KPeerA"),
            entity_sdk_files::members::member_entity(),
        );
        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        let out = w.output(&peers);
        let row = |id: &str| out.browse.items.iter().find(|i| i.open_path.as_deref() == Some(id)).cloned();
        let (mine, theirs) = (row(&mine).expect("my Notes is listed"), row(&theirs).expect("the synced Notes is listed"));
        assert_ne!(mine.name, theirs.name, "two folders labelled alike are told apart");
        assert_eq!(mine.detail, None, "a folder nobody syncs says nothing about sharing");
        assert!(
            theirs.detail.as_deref().is_some_and(|d| d.starts_with("Syncs with ")),
            "the synced one names who: {:?}",
            theirs.detail
        );
    }

    #[tokio::test]
    async fn shared_with_me_asks_every_known_peer_and_a_place_press_leaves_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let connections = crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers);
        for remote in ["2KPeerB", "2KPeerA"] {
            connections.add(remote);
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut w = FilesWindow::new(1, pid.clone());
        assert!(w.output(&peers).shared.is_none(), "a fresh window shows a place");
        w.handle_action(&event(shared::SHARED_EVENT, ""), &peers);
        let out = w.output(&peers).shared.expect("Shared with me is showing");
        let asked: Vec<&str> = out.owners.iter().map(|(p, _, _)| p.as_str()).collect();
        assert_eq!(asked, ["2KPeerA", "2KPeerB"], "every known peer is asked, once, in order");
        assert!(out.loading(), "nothing has answered yet, and the view must say so");
        assert!(out.open.is_none());

        // A value naming a folder no peer answered with opens nothing.
        w.handle_action(&event(shared::SHARED_OPEN_EVENT, "2KPeerA|0123456789abcdef0123456789abcdef"), &peers);
        assert!(w.output(&peers).shared.expect("still showing").open.is_none());

        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        assert!(w.output(&peers).shared.is_none(), "a place press leaves Shared with me");
    }

    #[tokio::test]
    async fn the_share_picker_and_the_shared_with_list_are_disjoint_by_construction() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let id = seed_person_folder(&peers, &pid, "Holiday", &[]);
        // Two remembered peers, through the product's own writer.
        let connections = crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers);
        for remote in ["2KPeerA", "2KPeerB"] {
            connections.add(remote);
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut w = FilesWindow::new(1, pid.clone());
        w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
        w.handle_action(&event(FOLDER_EVENT, &id), &peers);
        let sharing = w.output(&peers).folder_sharing.expect("inside a folder");
        assert_eq!(sharing.candidates.len(), 2, "{:?}", sharing.candidates);
        assert!(sharing.shared_with.is_empty());

        apply_folder_share(&writer, &pid, &id, "Holiday", "add", "2KPeerA", Ok(None), 10).await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let sharing = w.output(&peers).folder_sharing.expect("inside a folder");
        assert_eq!(sharing.shared_with.iter().map(|p| p.peer.as_str()).collect::<Vec<_>>(), ["2KPeerA"]);
        assert_eq!(sharing.candidates.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["2KPeerB"]);
        assert_eq!(sharing.selected, "2KPeerB", "the picker points at somebody it can actually share with");

        // ⛔ And the sharing panel does not exist outside one of the person's
        // folders: a PLACE is a lens and has no audience.
        w.handle_action(&event(FOLDER_EVENT, ""), &peers);
        assert!(w.output(&peers).folder_sharing.is_none());
    }

    /// ⭐⭐ **The grant the folder share implies is scoped to THAT folder** —
    /// checked through the product's own `policy_entries`, because the claim is
    /// about what a counterpart may read and not about what a manifest says.
    #[tokio::test]
    async fn a_folder_share_grants_that_folders_prefix_to_that_peer_and_nothing_else() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mine = crate::domain::files::person_files::mint_folder_id();
        let other = crate::domain::files::person_files::mint_folder_id();
        let share = crate::domain::share::Share::folder(
            &pid,
            &mine,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct("2KPeerA", 1)],
            1,
        );
        // One key, and it is the grantee's — never `default`, which is what a
        // publication files under. That is a fact about THIS act (a named
        // audience), not a rule about a person's files: a published folder is
        // F-7's publication attachment and is the person's to make (`B-112`).
        let keys = crate::domain::share::policy_keys(&share.audience);
        assert_eq!(keys, vec!["2KPeerA".to_string()]);
        let entries = crate::domain::share::policy_entries(std::slice::from_ref(&share), &pid, &[]);
        let (key, grants) = entries.iter().find(|(k, _)| k == "2KPeerA").expect("a grant for the peer");
        assert_eq!(key, "2KPeerA");
        assert!(!grants.is_empty());
        // Every resource the grant names, asserted on the SCOPE rather than on
        // a Debug dump — a `contains` over `{:?}` would also pass for a
        // resource that merely mentions the folder inside a wider one.
        let mine_prefix = crate::domain::files::person_files::folder_prefix(&pid, &mine);
        let other_prefix = crate::domain::files::person_files::folder_prefix(&pid, &other);
        let resources: Vec<String> =
            grants.iter().flat_map(|g| g.resources.include.iter().cloned()).collect();
        assert!(
            resources.iter().any(|r| *r == format!("{mine_prefix}*")),
            "the grant does not name the folder's subtree: {resources:?}"
        );
        assert!(
            !resources.iter().any(|r| r.starts_with(&other_prefix)),
            "the grant reaches another folder: {resources:?}"
        );
        // ⛔ And NOT the whole domain: `files/*` would be every folder the
        // person has, which is the difference between *this folder* and *my
        // files*.
        let domain = crate::domain::files::person_files::domain_prefix(&pid);
        assert!(
            !resources.iter().any(|r| *r == format!("{domain}*") || *r == domain),
            "the grant reaches the whole files domain: {resources:?}"
        );

        // ⛔⛔ **The BYTES, not only the records — and THIS folder's bytes only**
        // (`B-189`). They are read through the folder: the files handler's
        // `get-request` on this folder's prefix, and **no `system/content` entry
        // at all** — a namespace grant is a second authority, and the one every
        // folder shared reached the bytes of all of them (`B-187`, `FILES` A4-2).
        assert_eq!(share.content_namespace(&pid), None);
        let bytes: Vec<_> = grants
            .iter()
            .filter(|g| g.handlers.include.iter().any(|h| h == crate::domain::files::person_files::handler::PATTERN))
            .collect();
        assert_eq!(bytes.len(), 1, "one byte grant, the files handler's: {grants:?}");
        assert_eq!(bytes[0].resources.include, vec![format!("{mine_prefix}*")], "the byte grant is this folder's prefix");
        assert_eq!(bytes[0].operations.include, vec![crate::domain::files::person_files::handler::GET_REQUEST.to_string()], "and reads only");
        assert!(
            !grants.iter().any(|g| g.handlers.include.iter().any(|h| h == "system/content")),
            "a folder share names `system/content`: {grants:?}"
        );
        // …an offer's bytes are still the offers namespace, and the feed, which
        // keeps none, names none (`B-188`).
        let offer_share = crate::domain::share::Share::offer_list(&pid, 1);
        assert_eq!(offer_share.content_namespace(&pid).as_deref(), Some(crate::domain::files::file_offer::NAMESPACE));
        assert_eq!(crate::domain::share::Share::feed(&pid, 1).content_namespace(&pid), None);
    }

    /// ⛔ **Navigation is session-only, and the state entity still has exactly
    /// one field.** Persisting a `cwd` would add a second field to the form
    /// whose single field is what makes its hydration an *assign* — so this
    /// gate is on the entity, not on the behaviour.
    #[tokio::test]
    async fn walking_into_a_folder_writes_nothing_durable() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("live").to_entity());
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
    /// ⛔ `B-153` H7: **an export this tab cannot hold is refused before a file
    /// of it is read**, and its size comes off the rows: the records here name
    /// bytes this peer does not even hold, so a total read off the bodies would
    /// be zero and nothing would be refused. With room, it starts.
    #[test]
    fn an_export_past_the_headroom_is_refused_from_the_row_sizes_before_a_read() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let ten = vec![0u8; 10 << 20];
        seed_person_folder(&peers, &pid, "Big", &[("a.bin", &ten), ("b.bin", &ten)]);
        let w = FilesWindow::new(1, pid.clone());
        let sized = w.export_plan_sized(&peers, Place::MyFiles);
        assert_eq!(sized.iter().map(|(_, n)| n).sum::<u64>(), 20 << 20, "the total is the records' sizes");
        let why = FilesWindow::export_refusal(&sized, 64 << 20).expect("3 × 20 MiB + a peak does not fit in 64 MiB");
        assert!(why.contains("export was not started") && why.contains("20.0 MB"), "{why}");
        assert!(!why.contains("Reload"), "a reload cannot make a folder fit: {why}");
        assert_eq!(FilesWindow::export_refusal(&sized, 1 << 30), None, "with room it starts");

        upload::set_growable_for_test(Some(64 << 20));
        w.export_archive(&peers, Place::MyFiles, ArchiveFormat::Zip);
        upload::set_growable_for_test(None);
        assert!(
            matches!(w.notice.borrow().clone(), Some(FilesNotice::Error(m)) if m.contains("export was not started")),
            "the window says so: {:?}",
            w.notice.borrow()
        );
    }

    /// a path no two apps' files share.
    #[tokio::test]
    async fn an_export_plan_names_every_file_in_the_place_with_distinct_paths() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("{\"a\":1}").to_entity());
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, CHESS, 5_000), AppSave::new("old").to_entity());
        let w = FilesWindow::new(1, pid.clone());
        let plan = w.export_plan(&peers, Place::Saves);
        assert_eq!(
            plan,
            vec![
                // Named by the R12 key (`S-1`), so two publishers' `chess` stay two members.
                (format!("{CHESS}.json"), 0, ExportSource::Save { path: app_paths::app_save_path(APP_ID, &pid, CHESS) }),
                (
                    format!("backups/{CHESS}-5000.json"),
                    5,
                    ExportSource::Save { path: app_paths::app_backup_path(APP_ID, &pid, CHESS, 5_000) }
                ),
            ]
        );
        // …and a save's source is read with an await when the archive is built
        // (a large one is on disk), to the save's own state.
        let writer = peers.dispatch_handle(&pid).unwrap();
        let ExportSource::Save { path } = &plan[0].2 else { panic!("not a save source") };
        let read = writer.load_at(path).await.unwrap().expect("the save reads back");
        assert_eq!(AppSave::from_entity(&read).state, "{\"a\":1}");
        assert!(w.export_plan(&peers, Place::MyFiles).is_empty());
    }

    #[tokio::test]
    async fn places_filter_the_rows_and_a_backup_is_removable_but_a_live_save_is_not() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("live").to_entity());
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, CHESS, 5), AppSave::new("old").to_entity());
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
        w.handle_action(&event(REMOVE_EVENT, &FileRef::Save { key: CHESS.into() }.encode()), &peers);
        w.handle_action(&event(REMOVE_EVENT, &FileRef::Backup { key: CHESS.into(), stamp: 5 }.encode()), &peers);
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
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("live").to_entity());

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
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("live").to_entity());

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
        peers.seed_write(&pid, app_paths::app_save_path(APP_ID, &pid, CHESS), AppSave::new("live").to_entity());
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
            crate::shell::windowing::window::Hydration::Adopted,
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
            crate::shell::views::chain_trace::model::STATE_TYPE,
            FilesViewState { chosen: Some(Place::Offered) }.to_entity().data,
        )
        .expect("foreign entity well-formed");
        peers.seed_write(&pid, app_paths::window_state_path(APP_ID, &pid, 1), foreign);

        let mut w = FilesWindow::new(1, pid.clone());
        w.initialize(&peers);
        assert_eq!(w.chosen.lock().unwrap().chosen, None, "not ours, so not adopted");
        assert_eq!(
            w.hydrate_durable_for_test(&peers).await,
            crate::shell::windowing::window::Hydration::NonePersisted,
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

    /// `B-148` probe: what one render costs while an upload lands, at several N.
    /// The browser trapped OOM in `read_folder` under `output()` at ~1,500 files.
    /// Not a gate: `make test-one T="--ignored render_cost_while_uploading"`.
    #[tokio::test]
    #[ignore = "measurement probe; run by hand"]
    async fn render_cost_while_uploading() {
        fn rss_mb() -> f64 {
            let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
            s.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) * 4096.0 / 1_048_576.0
        }
        for n in [500usize, 1000, 1500] {
            let peers = Peers::new_direct();
            let pid = peers.primary_peer_id().to_string();
            let dispatch = peers.dispatch_handle(&pid).expect("routed");
            let made = crate::domain::files::person_files::create_folder(&dispatch, "Holiday").await.expect("folder");
            let mut w = FilesWindow::new(1, pid.clone());
            w.handle_action(&event(PLACE_EVENT, Place::MyFiles.key()), &peers);
            w.handle_action(&event(FOLDER_EVENT, &made.id), &peers);
            let jobs: Vec<upload::Job> = (0..n)
                .map(|i| upload::Job {
                    pending: upload::Pending::ready(format!("small-{i:04}.txt"), vec![b'x'; 200 + (i * 997) % 3800]),
                    dest: upload::Dest::Folder { folder: made.id.clone(), rel: format!("small-{i:04}.txt") },
                })
                .collect();
            let batch = Rc::new(upload::Batch::default());
            batch.enqueue(jobs);
            let start_rss = rss_mb();
            let worst = Rc::new(Cell::new(0f64));
            let total = Rc::new(Cell::new(0f64));
            // The widest gap between two ticks. Each file ends in a tick, and so
            // does the batch AFTER its one `resume` (the commit over every path),
            // so the last gap is the commit — the handoff's first suspect for
            // the browser's 5.4 s stall.
            let (gap, last_gap, prev) = (Rc::new(Cell::new(0f64)), Rc::new(Cell::new(0f64)), Rc::new(Cell::new(None::<std::time::Instant>)));
            let (wr, tr, ww, pp) = (worst.clone(), total.clone(), &w, &peers);
            let (gr, lg, pv) = (gap.clone(), last_gap.clone(), prev.clone());
            let t0 = std::time::Instant::now();
            upload::run(dispatch.clone(), batch, "Files Hub".into(), move || {
                let t = std::time::Instant::now();
                if let Some(p) = pv.get() {
                    let g = t.duration_since(p).as_secs_f64();
                    gr.set(gr.get().max(g));
                    lg.set(g);
                }
                let out = ww.output(pp);
                std::hint::black_box(&out);
                let dt = t.elapsed().as_secs_f64();
                wr.set(wr.get().max(dt));
                tr.set(tr.get() + dt);
                pv.set(Some(std::time::Instant::now()));
            })
            .await;
            let out = w.output(&peers);
            eprintln!(
                "[B-148] n={n}: listed {} · upload+renders {:.1}s · renders {:.1}s · worst render {:.0} ms · widest tick gap {:.0} ms · the commit (last gap) {:.0} ms · rss {:.0} → {:.0} MB",
                out.browse.items.len(),
                t0.elapsed().as_secs_f64(),
                total.get(),
                worst.get() * 1000.0,
                gap.get() * 1000.0,
                last_gap.get() * 1000.0,
                start_rss,
                rss_mb()
            );
        }
    }

    /// `B-148` probe, second half: memory when every file is its own version
    /// (the pre-fix upload, or any write after a pull RESUMED versioning mid-batch).
    #[tokio::test]
    #[ignore = "measurement probe; run by hand"]
    async fn memory_when_each_file_is_a_version() {
        fn rss_mb() -> f64 {
            let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
            s.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) * 4096.0 / 1_048_576.0
        }
        for n in [500usize, 1000, 1500] {
            let peers = Peers::new_direct();
            let pid = peers.primary_peer_id().to_string();
            let dispatch = peers.dispatch_handle(&pid).expect("routed");
            let made = crate::domain::files::person_files::create_folder(&dispatch, "Holiday").await.expect("folder");
            let before = rss_mb();
            let t0 = std::time::Instant::now();
            for i in 0..n {
                let bytes = vec![b'x'; 200 + (i * 997) % 3800];
                crate::domain::files::person_files::place_bytes(&dispatch, &made.id, &format!("small-{i:04}.txt"), &bytes, None, None, None)
                    .await
                    .expect("placed");
            }
            eprintln!("[B-148 versioned] n={n}: {:.1}s · rss {:.0} → {:.0} MB", t0.elapsed().as_secs_f64(), before, rss_mb());
        }
    }
}
