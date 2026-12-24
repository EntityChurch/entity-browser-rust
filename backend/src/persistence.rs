//! Persistence — the backend peer's own storage, on the spec layout
//! (`GUIDE-PERSISTENCE.md` §1):
//! ```text
//! $ENTITY_DATA_DIR or ~/.entity/peers/{name}/
//!   ├── keypair        ← PEM, restored at startup
//!   ├── config.toml    ← storage_backend, label
//!   ├── store.db       ← SQLite tree (when storage_backend = "sqlite")
//!   └── b.lock         ← held by the running B: one per folder (`B-203`)
//! ```
//!
//! ⭐ **The layout is the SDK's** (`entity_sdk::peer_folders`, `-09-h` step 2, A7): the root, the
//! name rule, collision, ownership and `config.toml`'s read and write are the code every native host
//! runs. What is B's here: the `managed_by = "tauri"` marker, the service flags and their defaults,
//! and the legacy migration.
//!
//! Desktop-specific: the legacy migration source is
//! `~/.entity/backend-peers/{peer_id}` (flat PEM + sidecar `.meta` /
//! `.pub` files), distinct from the frontend's legacy `~/.entity/keys/`.
//!
//! ⚠ `managed_by = "tauri"` below is a string in the **person's `config.toml`**,
//! so the word outlives any decision about the shell: renaming it is a
//! migration, not an edit.

use std::path::{Path, PathBuf};

use entity_crypto::Keypair;
use entity_sdk::peer_folders::{self, Owner, PeerFolders};

/// The store under the data root (`ENTITY_DATA_DIR`, else `~/.entity`), read per call so a test or
/// an operator can redirect it.
fn folders() -> PeerFolders {
    PeerFolders::resolve(None)
}

/// ⛔ **Where B's own state lives on disk**, declared to the kernel so no `host/filesystem` root
/// reaches it (DOMAIN-LOCAL-FILES §11c, L-10; core-rust `-13-f` `CR-13f-1`): every peer folder
/// (keys, `config.toml`, stores, `b.lock`), the CLI's `identities/` — another peer this host runs is
/// ours to keep out too — and the two legacy key folders, plus the store when it sits elsewhere.
///
/// ⛔ **Not the whole data root**: the share is `tori-share/` beside these (`ensure_share_root`),
/// and declaring the root would refuse every path in it — a share that mounts and serves nothing.
/// The same cut as core-rust's CLI peer (`cmd/entity-peer` `own_state`).
pub(crate) fn own_state(store: Option<&Path>) -> entity_peer::local_files::OwnState {
    let f = folders();
    entity_peer::local_files::OwnState::at(
        [f.peers_dir(), f.root().join("identities"), legacy_backend_peers_dir(), f.root().join("keys")]
            .into_iter()
            .chain(store.map(Path::to_path_buf)),
    )
}

/// ⭐ **The format of the desktop's data, and the floor that keeps an older desktop off newer data**
/// (`B-460`). A desktop updates by installing another installer over this one, so running an OLDER
/// build against data a newer one converted is ordinary (`memory/desktop-tauri`, rollback exposure):
/// with no floor it opened that data blind. The browser has the same floor (`profile.newer.*`).
///
/// **Raise it** in the release whose desktop converts what it stores, in the same commit as the
/// conversion; a lower number on disk is an upgrade and is rewritten, a higher one refuses the run.
/// `1`: 0.12.0, the first desktop release (its files and kept conversations converted once).
const DATA_FORMAT: u32 = 1;

/// The marker, in the data root: this app's own, beside a store other tools share.
const FORMAT_FILE: &str = "entity-browser-desktop.format";

/// ⛔ **Run before any peer starts.** `Ok` records this version's format when none, or an older one,
/// is there; `Err` is a newer desktop's data, or a marker this version cannot read, and nothing has
/// been opened or changed.
pub fn check_data_format() -> Result<(), crate::Fatal> {
    check_data_format_in(folders().root())
}

fn check_data_format_in(root: &Path) -> Result<(), crate::Fatal> {
    let file = root.join(FORMAT_FILE);
    let record = || {
        if let Err(e) = std::fs::create_dir_all(root).and_then(|()| std::fs::write(&file, format!("{DATA_FORMAT}\n"))) {
            log::warn!("could not record the data format at {}: {e}", file.display());
        }
    };
    let refuse = |what: String| crate::Fatal {
        message: format!(
            "The data in {} was {what}. Nothing has been opened or changed, and your data is safe. \
             Install the newest version of Entity Browser to continue.",
            root.display()
        ),
    };
    match std::fs::read_to_string(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            record();
            Ok(())
        }
        Err(e) => Err(crate::Fatal { message: format!("cannot read {}: {e}", file.display()) }),
        Ok(text) => match text.trim().parse::<u32>() {
            Ok(found) if found == DATA_FORMAT => Ok(()),
            Ok(found) if found < DATA_FORMAT => {
                record();
                Ok(())
            }
            Ok(found) => Err(refuse(format!(
                "saved by a newer version of Entity Browser (data format {found}; this version reads up to {DATA_FORMAT})"
            ))),
            Err(_) => Err(refuse(format!("marked with a data format this version cannot read ({})", file.display()))),
        },
    }
}

fn legacy_backend_peers_dir() -> PathBuf {
    folders().root().join("backend-peers")
}

/// Locate a peer directory by id, **restricted to identities Tori manages**.
///
/// Every mutating caller (delete, config toggles) goes through this. The shared store holds foreign
/// identities, and a mutation addressed by peer-id alone would happily `remove_dir_all` or rewrite
/// the `config.toml` of another tool's fixture.
fn find_managed_peer_dir_by_id(peer_id: &str) -> Option<PathBuf> {
    folders().find(peer_id, Owner::Marked(MANAGED_BY_TAURI))
}

struct PeerConfigFile {
    storage_backend: String,
    label: Option<String>,
    /// Serve `system/signaling` — act as a §6.5 rendezvous for peers that
    /// reach this listener. **Absent from a readable document means TRUE**
    /// since 2026-09-07; see [`read_config`] for why the default moved and
    /// what it does and does not widen.
    signaling_node: bool,
    /// Ask the router to forward this peer's listening port from the internet
    /// (PCP / NAT-PMP). **Absent means false.**
    ///
    /// This used to read *"the same fail-closed reading as `signaling_node`"*.
    /// It is no longer the same reading — that one defaults ON as of
    /// 2026-09-07 and this one does not, which is now the **only** difference
    /// between them and is the whole reason flipping the other two was safe.
    /// Its two neighbours bind on this LAN; this one changes who can reach the
    /// listener from *this LAN* to *anyone on the internet*. It stays opt-in.
    port_mapping: bool,
    /// Serve the SPA over HTTP so another device on this network can load it
    /// (`app_server.rs`). **Absent from a readable document means TRUE** since
    /// 2026-09-07, like `signaling_node` and unlike `port_mapping`.
    ///
    /// Unlike them this one takes effect **live** — it is an independent TCP
    /// listener, not something mounted on the peer builder or bound to the port
    /// this run happened to get — so the flag is persistence only and the
    /// toggle never restarts the peer.
    app_server: bool,
    /// **Run this peer** — for the system backend, *the desktop is its native
    /// peer*: Tauri starts it at launch, and the window's boot does not start
    /// one that was switched off. **Absent from a readable document means TRUE**
    /// ([`DEFAULT_ENABLED`]); an explicit `false` is the person's and is kept.
    enabled: bool,
    /// Let the manager open a shell on this host (`host/process`, `B-375`). **Absent means
    /// false** ([`DEFAULT_TERMINAL`]): a shell acts as the account this peer runs as.
    terminal: bool,
}

/// **The no-document defaults, and they are deliberately NOT the absent-key
/// defaults.**
///
/// This value is returned only when `config.toml` is missing or does not
/// parse. *"The deployer's document says nothing about this key"* and *"there
/// is no readable document"* are different facts and they license different
/// actions — the same split `deployment_config::read_document` draws one tier
/// up. A key absent from a document we read fine is a default we get to
/// choose; a document we could not read is not permission to open a listener,
/// so this stays fail-closed on all three.
///
/// In practice such a peer is not adopted at all — [`MANAGED_BY_TAURI`] needs
/// `managed_by`, which an unreadable document also cannot supply — so this is
/// belt-and-braces. It is written down because the two paths share a function
/// and the next person to widen a default here should have to notice that.
impl Default for PeerConfigFile {
    fn default() -> Self {
        Self {
            storage_backend: "sqlite".into(),
            label: None,
            signaling_node: false,
            port_mapping: false,
            app_server: false,
            enabled: false,
            terminal: false,
        }
    }
}

/// Serve a §6.5 rendezvous unless the peer's document says otherwise.
///
/// One expression, consumed by [`read_config`]'s absent-key arm **and** by
/// every in-memory construction of a newly created peer in `lib.rs`. Those are
/// the same decision taken in two places — once for this session, once for
/// every later launch — and a peer that serves now and not after a restart is
/// the drift this constant exists to make impossible (AP44: if the rule needs
/// the word *every*, the structure has to enforce it, not a comment).
pub const DEFAULT_SIGNALING_NODE: bool = true;

/// Serve the SPA over HTTP unless the peer's document says otherwise. Same
/// single-expression rule as [`DEFAULT_SIGNALING_NODE`].
pub const DEFAULT_APP_SERVER: bool = true;

/// **Never** ask the router to forward a port unless explicitly told to.
///
/// Deliberately the odd one out, and it must stay that way: its two
/// neighbours bind on this LAN, this one reaches past it to the whole
/// internet. Do not fold it in with them later because they read alike in a
/// struct.
pub const DEFAULT_PORT_MAPPING: bool = false;

/// Run the system backend unless the peer's document says otherwise. The
/// desktop **is** its native peer (operator, 2026-11-12 and 2026-11-26); the
/// window is a front end to it. Same single-expression rule as
/// [`DEFAULT_SIGNALING_NODE`].
pub const DEFAULT_ENABLED: bool = true;

/// **Never** serve a shell unless explicitly told to (`B-375`). Like
/// [`DEFAULT_PORT_MAPPING`] and for a stronger reason: a shell is everything the
/// account this peer runs as can do. A feature existing is not a feature handed
/// out (the operator, 12-13).
pub const DEFAULT_TERMINAL: bool = false;

/// **A probe image for builds, if this peer's `config.toml` names one** (`workload_runner =
/// "<repository>@sha256:<digest>"`, `crate::builds`). No longer needed (`B-406`): builds are served
/// either way, and with none the no-op probe runs on a build's own first image. Read at start; the
/// reference is checked when the driver is made, so a malformed one is refused there with its reason.
pub fn workload_runner(dir: &Path) -> Option<String> {
    peer_folders::read_config(dir)?
        .get("workload_runner")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parse one peer's `config.toml`.
///
/// # The rendezvous and app-server defaults moved to ON (2026-09-07)
///
/// A freshly installed desktop used to be neither a rendezvous nor an app
/// server, so the zero-configuration LAN path — *walk to the other device,
/// type this URL, you are paired before the app boots* — existed in full and
/// was switched off. Every visitor had to already know about two toggles in
/// System Overview to find them. The operator's call: on by default,
/// configurable.
///
/// **What this widens, precisely.** The peer binds its WebSocket listener
/// (rendezvous) and an HTTP listener for the SPA, **on this LAN only**. The
/// seeded grant is exactly the three signaling operations on exactly
/// `system/signaling` with an empty resource scope — not a wildcard, and it
/// grants nothing on `host/filesystem`, so this does not widen access to the file
/// share. A node writes no disk and keeps nothing (§1.3); its exposure is
/// bounded by `Limits::default` (§5: ≤8 KiB per blob, ≤32 blobs per key, 60 s
/// TTL, a cap on live keys).
///
/// **`port_mapping` deliberately did NOT move**, and that is the whole reason
/// this is a safe default to flip. It is the one flag that changes reach from
/// *this LAN* to *anyone on the internet*, so it stays opt-in and fail-closed.
/// A default that opens a door on your desk is a different decision from one
/// that opens a door on the street; do not fold them together later because
/// they read alike in a struct.
///
/// **An explicit `false` is preserved.** `set_peer_flag` writes the key, so a
/// user who turned either off keeps it off across this change and across
/// upgrades. Only a document that never mentioned the key adopts the new
/// default — which is every peer this app has ever created, since
/// `peer_folders::create` emits neither key.
fn read_config(dir: &Path) -> PeerConfigFile {
    let Some(table) = peer_folders::read_config(dir) else {
        return PeerConfigFile::default();
    };
    PeerConfigFile {
        storage_backend: peer_folders::storage_backend(Some(&table)).to_string(),
        label: peer_folders::label(Some(&table)),
        signaling_node: table
            .get("signaling_node")
            .and_then(|v| v.as_bool())
            .unwrap_or(DEFAULT_SIGNALING_NODE),
        port_mapping: table
            .get("port_mapping")
            .and_then(|v| v.as_bool())
            .unwrap_or(DEFAULT_PORT_MAPPING),
        app_server: table
            .get("app_server")
            .and_then(|v| v.as_bool())
            .unwrap_or(DEFAULT_APP_SERVER),
        enabled: table
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(DEFAULT_ENABLED),
        terminal: table
            .get("terminal")
            .and_then(|v| v.as_bool())
            .unwrap_or(DEFAULT_TERMINAL),
    }
}

/// Flip the persisted "serve rendezvous" setting for one peer, preserving the
/// rest of its `config.toml`.
///
/// Returns whether the write landed. A peer whose directory cannot be found is
/// `false` rather than a panic — the caller surfaces that as a failed toggle.
///
/// **Rewrites the file from the parsed table** rather than appending a line, so
/// flipping twice cannot leave two `signaling_node` keys with the first one
/// winning (toml takes the first, which would make the toggle appear to stop
/// working after one use).
pub fn set_signaling_node(peer_id: &str, enabled: bool) -> bool {
    set_peer_flag(peer_id, "signaling_node", enabled)
}

/// Flip the persisted "ask the router to forward my port" setting.
/// See [`set_peer_flag`] for the round-trip rule both toggles depend on.
pub fn set_port_mapping(peer_id: &str, enabled: bool) -> bool {
    set_peer_flag(peer_id, "port_mapping", enabled)
}

/// Flip the persisted "let the manager open a shell here" setting. Applied on
/// restart, like the rendezvous: the bridge is installed and the grant seeded
/// when the peer is built.
pub fn set_terminal(peer_id: &str, enabled: bool) -> bool {
    set_peer_flag(peer_id, "terminal", enabled)
}

/// Flip the persisted "serve the SPA over HTTP" setting.
///
/// Persistence only — the server itself starts and stops live, so unlike its
/// two neighbours this write is not followed by a peer restart.
pub fn set_app_server(peer_id: &str, enabled: bool) -> bool {
    set_peer_flag(peer_id, "app_server", enabled)
}

/// Flip the persisted "run this peer" setting. Persistence only — the caller
/// starts or stops the peer.
pub fn set_enabled(peer_id: &str, enabled: bool) -> bool {
    set_peer_flag(peer_id, "enabled", enabled)
}

/// Flip one boolean in a peer's `config.toml`, preserving the rest.
///
/// Parameterized rather than copied per setting: the second toggle would
/// otherwise be a second copy of the round-trip rule below, and a copy is where
/// one of them quietly starts appending instead.
fn set_peer_flag(peer_id: &str, key: &str, enabled: bool) -> bool {
    let Some(dir) = find_managed_peer_dir_by_id(peer_id) else {
        log::warn!("set_peer_flag({key}): no managed peer dir for {}", peer_id);
        return false;
    };
    match peer_folders::update_config(&dir, |t| {
        t.insert(key.into(), peer_folders::Value::Boolean(enabled));
    }) {
        Ok(()) => {
            log::info!(
                "Backend peer {} {} = {}",
                &peer_id[..12.min(peer_id.len())],
                key,
                enabled
            );
            true
        }
        Err(e) => {
            log::warn!("set_peer_flag({key}): write in {:?} failed: {}", dir, e);
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Tauri-specific high-level API
// ---------------------------------------------------------------------------

/// One backend peer record loaded from disk. The `sqlite_path` is the
/// concrete `peers/{name}/store.db` location to pass to
/// `PeerContextBuilder::sqlite()` when the peer is started.
pub struct LoadedBackendPeer {
    pub peer_id: String,
    pub keypair: Keypair,
    pub label: Option<String>,
    pub sqlite_path: Option<PathBuf>,
    /// Persisted "serve §6.5 rendezvous" setting. Consulted at start, where
    /// `signaling_node::resolve_enabled` lets the environment override it.
    pub signaling_node: bool,
    /// Persisted "ask the router to forward my port" setting. Consulted at
    /// start, where `port_mapping::resolve_enabled` lets the environment
    /// override it.
    pub port_mapping: bool,
    /// Persisted "serve the SPA over HTTP" setting (`app_server.rs`).
    pub app_server: bool,
    /// Persisted "run this peer" setting ([`DEFAULT_ENABLED`]).
    pub enabled: bool,
    /// Persisted "let the manager open a shell here" setting ([`DEFAULT_TERMINAL`]).
    pub terminal: bool,
}

pub fn save_peer(keypair: &Keypair, label: Option<&str>) -> Option<PathBuf> {
    let peer_id = keypair.peer_id().to_string();
    match folders().create(keypair, label, Some(MANAGED_BY_TAURI)) {
        Ok(dir) => {
            log::info!("Backend peer {} saved to {:?}", &peer_id[..12.min(peer_id.len())], dir);
            Some(dir.join(peer_folders::STORE))
        }
        Err(e) => {
            log::error!("Failed to save peer {}: {}", peer_id, e);
            None
        }
    }
}

/// The `managed_by` value Tori stamps on identities it creates, and the
/// [`Owner::Marked`] every list, lookup and delete here asks for: does this
/// directory hold an identity **Tori manages**, as opposed to one that merely
/// lives on this machine?
///
/// The distinction is the whole point of the marker and it is not
/// cosmetic. `~/.entity/peers/` is shared: on a developer box it accumulates
/// conformance-harness identities, CLI peers and sibling-repo fixtures, and
/// every one of them is a valid keypair in the spec layout. Adopting them all
/// (which is what this module did until 2026-08-21) means Tori holds ~1500
/// foreign secret keys in memory and offers a Start button that would create a
/// `store.db` inside another tool's fixture directory and run a peer under a
/// key Tori never issued.
///
/// **`config.toml` presence is NOT the discriminator** — measured on a real
/// box, 317 of 1514 directories carried one (the CLI writes them too) while
/// exactly 3 carried `managed_by = "tauri"`, and those 3 were precisely the
/// peers the app already knew about.
const MANAGED_BY_TAURI: &str = "tauri";

/// An identity present in the machine-wide store that Tori does **not**
/// manage. Carries no keypair, deliberately: the point of the split is that
/// these are listed, never adopted, so the secret never enters our process.
pub struct UnmanagedIdentity {
    /// The directory name under `peers/` — what the owning tool called it,
    /// and the only human-meaningful label we have for it.
    pub name: String,
    pub peer_id: String,
}

/// Load the backend peers **Tori manages**. Foreign identities sharing the
/// store are skipped — see [`MANAGED_BY_TAURI`] — and reported as a count so a
/// developer box with a large shared store says so once in the log rather than
/// silently producing a short list.
pub fn load_all_peers() -> Vec<LoadedBackendPeer> {
    migrate_legacy_layout_if_needed();

    let store = folders();
    // `list` checks the marker BEFORE it reads a keypair: an unmanaged identity's secret key must
    // never be loaded into this process at all.
    let peers: Vec<LoadedBackendPeer> = store
        .list(Owner::Marked(MANAGED_BY_TAURI))
        .into_iter()
        .map(|folder| {
            let cfg = read_config(&folder.dir);
            let sqlite_path = (cfg.storage_backend == "sqlite").then(|| folder.dir.join(peer_folders::STORE));
            LoadedBackendPeer {
                peer_id: folder.peer_id(),
                keypair: folder.keypair,
                label: cfg.label,
                sqlite_path,
                signaling_node: cfg.signaling_node,
                port_mapping: cfg.port_mapping,
                app_server: cfg.app_server,
                enabled: cfg.enabled,
                terminal: cfg.terminal,
            }
        })
        .collect();
    let skipped = store.count_not(Owner::Marked(MANAGED_BY_TAURI));
    let dir = store.peers_dir();
    if skipped > 0 {
        log::info!(
            "Loaded {} managed backend peer(s) from {:?}; {} other identit{} in this \
             shared store are not managed by Tori and were not adopted",
            peers.len(),
            dir,
            skipped,
            if skipped == 1 { "y" } else { "ies" },
        );
    } else {
        log::info!("Loaded {} backend peer(s) from {:?}", peers.len(), dir);
    }
    peers
}

/// How many identities in the shared store are not ours — **without parsing a
/// single keypair**.
///
/// The cheap counterpart to [`list_unmanaged_identities`], for the one-line
/// startup report. On a developer box the difference is 1500 Ed25519 parses
/// against 1500 small file reads, and the report does not need the ids.
pub fn count_unmanaged_identities() -> usize {
    folders().count_not(Owner::Marked(MANAGED_BY_TAURI))
}

/// Enumerate the identities in the shared store that Tori does not manage.
///
/// **On demand, never at startup.** Listing them is reasonable — they really
/// are peer identities on this computer — but it costs a keypair parse each,
/// and the startup path has no reason to pay it. The keypair is dropped as
/// soon as the peer-id is derived from it.
pub fn list_unmanaged_identities() -> Vec<UnmanagedIdentity> {
    folders()
        .list_not(Owner::Marked(MANAGED_BY_TAURI))
        .into_iter()
        .map(|f| UnmanagedIdentity { peer_id: f.peer_id(), name: f.name })
        .collect()
}

pub fn delete_peer(peer_id: &str) {
    match folders().delete(peer_id, MANAGED_BY_TAURI) {
        Ok(true) => log::info!("Deleted backend peer {}", &peer_id[..12.min(peer_id.len())]),
        Ok(false) => {}
        Err(e) => log::warn!("Failed to remove the peer dir of {}: {}", peer_id, e),
    }
}

/// Idempotent migration of the legacy `backend-peers/{peer_id}` layout
/// into `peers/{name}/{keypair, config.toml}`. Runs once per startup
/// before `load_all_peers`. Skips peers that already exist in the new
/// layout (matched by peer-id).
fn migrate_legacy_layout_if_needed() {
    let legacy = legacy_backend_peers_dir();
    if !legacy.exists() {
        return;
    }
    let entries = match std::fs::read_dir(&legacy) {
        Ok(e) => e,
        Err(_) => return,
    };

    let store = folders();
    let mut migrated = 0usize;
    for entry in entries.flatten() {
        let pem_path = entry.path();
        if let Some(ext) = pem_path.extension() {
            if ext == "pub" || ext == "meta" {
                continue;
            }
        }
        if !pem_path.is_file() {
            continue;
        }
        let keypair = match Keypair::load_from_file(&pem_path) {
            Ok(kp) => kp,
            Err(_) => continue,
        };
        let pid = keypair.peer_id().to_string();
        // The whole store, not only ours: re-migrating an identity already present under another
        // tool's name would duplicate it.
        if store.find(&pid, Owner::Any).is_some() {
            continue;
        }
        let label = std::fs::read_to_string(legacy.join(format!("{}.meta", pid)))
            .ok()
            .filter(|s| !s.is_empty());
        if let Err(e) = store.create(&keypair, label.as_deref(), Some(MANAGED_BY_TAURI)) {
            log::warn!("migrate: {} failed: {}", pid, e);
            continue;
        }
        migrated += 1;
    }
    if migrated > 0 {
        log::info!("Migrated {} backend peer(s) from legacy layout", migrated);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// `B-460`: no marker or an older one is recorded and runs; a newer or unreadable one refuses and
    /// leaves the marker as it was. Falsify: the `found > DATA_FORMAT` arm returning `Ok` ⇒ RED.
    #[test]
    fn an_older_desktop_refuses_data_a_newer_one_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("entity");
        let file = root.join(super::FORMAT_FILE);

        assert!(super::check_data_format_in(&root).is_ok(), "first run");
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), super::DATA_FORMAT.to_string());

        std::fs::write(&file, "0\n").unwrap();
        assert!(super::check_data_format_in(&root).is_ok(), "an upgrade");
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), super::DATA_FORMAT.to_string());

        let newer = (super::DATA_FORMAT + 1).to_string();
        std::fs::write(&file, &newer).unwrap();
        let fatal = super::check_data_format_in(&root).expect_err("newer data refuses the run");
        assert!(fatal.message.contains("newer version") && fatal.message.contains("Nothing has been opened"), "{}", fatal.message);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), newer, "the marker is left as it was");

        std::fs::write(&file, "not a number").unwrap();
        assert!(super::check_data_format_in(&root).is_err(), "an unreadable marker refuses too");
    }

    /// ⛔ L-10: B's keys, stores and the legacy key folders are its declared state; the share beside
    /// them is not. Falsify: declare `folders().root()` (red: the share is inside it, so it would
    /// mount and serve nothing), or drop `peers_dir()` (red: the keypair is outside it).
    #[test]
    fn own_state_holds_every_key_and_store_and_not_the_share_beside_them() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let store = save_peer(&Keypair::generate(), Some("B")).expect("saved");
        let elsewhere = tmp.path().join("elsewhere/store.db");
        let own = own_state(Some(&elsewhere));
        for held in [
            store.parent().unwrap().join(peer_folders::KEYPAIR),
            store.clone(),
            tmp.path().join("identities/main.key"),
            tmp.path().join("backend-peers/abc"),
            tmp.path().join("keys/abc"),
            elsewhere.clone(),
        ] {
            assert!(own.contains(&held), "{held:?} is B's own state");
        }
        for served in [tmp.path().join("tori-share/welcome.txt"), tmp.path().join("elsewhere/notes.txt")] {
            assert!(!own.contains(&served), "{served:?} is not B's state");
        }

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[test]
    fn save_load_round_trip() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        let saved = save_peer(&kp, Some("Backend One"));
        assert!(saved.is_some(), "save_peer should return sqlite path");

        let loaded = load_all_peers();
        assert_eq!(loaded.len(), 1);
        let p = &loaded[0];
        assert_eq!(p.peer_id, pid);
        assert_eq!(p.label.as_deref(), Some("Backend One"));
        assert!(p.sqlite_path.as_ref().unwrap().ends_with("store.db"));

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    /// ⭐ **A7: a label with a backslash does not lose the peer.** The config used to be formatted by
    /// hand, escaping only `"`; `C:\peers` wrote an invalid escape, the file stopped parsing, the
    /// marker with it, and the next launch did not adopt the person's own peer.
    #[test]
    fn a_peer_labelled_with_a_backslash_is_still_ours_after_a_restart() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        save_peer(&kp, Some("C:\\peers")).expect("saved");
        let loaded = load_all_peers();
        assert_eq!(loaded.len(), 1, "the person's own peer must be adopted again");
        assert_eq!(loaded[0].label.as_deref(), Some("C:\\peers"));
        assert!(set_enabled(&kp.peer_id().to_string(), false), "and stays reconfigurable");

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[test]
    fn delete_removes_peer_directory() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        save_peer(&kp, None);
        assert_eq!(load_all_peers().len(), 1);

        delete_peer(&pid);
        assert_eq!(load_all_peers().len(), 0);

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[test]
    fn migrates_legacy_backend_peers_layout() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        // Seed legacy backend-peers layout.
        let legacy_dir = tmp.path().join("backend-peers");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        kp.save_to_file(&legacy_dir.join(&pid)).unwrap();
        std::fs::write(legacy_dir.join(format!("{}.meta", pid)), "Legacy Backend").unwrap();

        // load_all_peers triggers migration.
        let peers = load_all_peers();
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].peer_id, pid);
        assert_eq!(peers[0].label.as_deref(), Some("Legacy Backend"));
        assert!(peers[0].sqlite_path.is_some());

        // Idempotent.
        assert_eq!(load_all_peers().len(), 1);

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    /// Seed a foreign identity the way the shared store really acquires them:
    /// a valid keypair in the spec layout, written by some other tool.
    /// `config` is what that tool left behind — `None` for the conformance
    /// harness (keypair only), or a `config.toml` with no `managed_by`, which
    /// is what the CLI writes.
    fn seed_foreign_identity(root: &Path, name: &str, config: Option<&str>) -> String {
        let dir = root.join("peers").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let kp = Keypair::generate();
        kp.save_to_file(&dir.join("keypair")).unwrap();
        if let Some(body) = config {
            std::fs::write(dir.join("config.toml"), body).unwrap();
        }
        kp.peer_id().to_string()
    }

    /// `~/.entity/peers/` is the machine-wide identity store, not Tori's
    /// private one. Both shapes of foreign identity must be **listed** (they
    /// are genuinely peer identities on this computer) and **never adopted**
    /// — adoption means holding a foreign secret key and offering a Start
    /// button that would create a `store.db` in another tool's directory.
    ///
    /// Note what this test does NOT assert on: the presence of `config.toml`.
    /// That was the tempting discriminator and it is wrong — measured on a
    /// real box, 317 of 1514 foreign directories carried one.
    #[test]
    fn an_identity_this_app_did_not_create_is_listed_but_never_adopted() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let ours = Keypair::generate();
        let our_pid = ours.peer_id().to_string();
        save_peer(&ours, Some("Ours"));

        // The conformance harness: keypair, nothing else.
        let bare = seed_foreign_identity(tmp.path(), "vcref-c1002544", None);
        // The CLI: a config.toml in the spec layout, but not ours.
        let cli = seed_foreign_identity(
            tmp.path(),
            "test-rust",
            Some("storage_backend = \"sqlite\"\nlabel = \"CLI peer\"\n"),
        );

        let adopted = load_all_peers();
        assert_eq!(
            adopted.iter().map(|p| p.peer_id.clone()).collect::<Vec<_>>(),
            vec![our_pid.clone()],
            "only the identity Tori created may be adopted",
        );

        let present: Vec<String> =
            list_unmanaged_identities().into_iter().map(|i| i.peer_id).collect();
        assert!(present.contains(&bare), "a bare foreign identity must still be listed");
        assert!(present.contains(&cli), "a CLI-written identity must still be listed");
        assert!(
            !present.contains(&our_pid),
            "our own peer is managed and must not also appear as unmanaged",
        );

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    /// A mutation addressed by peer-id alone would reach into the shared store.
    /// Not reachable from the UI today; the guard sits at the lookup so it does
    /// not depend on that staying true.
    #[test]
    fn a_foreign_identity_cannot_be_deleted_or_reconfigured_by_id() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let pid = seed_foreign_identity(tmp.path(), "someone-elses", None);
        let dir = tmp.path().join("peers").join("someone-elses");

        delete_peer(&pid);
        assert!(dir.join("keypair").exists(), "delete must not touch a foreign identity");

        assert!(!set_signaling_node(&pid, true), "a foreign identity has no togglable config");
        assert!(
            !dir.join("config.toml").exists(),
            "and the refused toggle must not have written one",
        );

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    /// **The document a fresh install writes must actually round-trip to the
    /// shipped defaults.**
    ///
    /// The defaults live in `read_config`'s absent-key arm, so they apply only
    /// while `peer_folders::create` keeps *not* emitting those keys. Nothing
    /// but this test connects the two: adding `signaling_node = false` to the
    /// written document would silently disable the default for every new peer
    /// and leave `DEFAULT_SIGNALING_NODE` sitting there reading as if it were
    /// in force. That is the shape this repo keeps paying for — a rule whose
    /// enforcement point does not actually reach the thing it names.
    ///
    /// It asserts the round trip, not the literals: `assert_eq!(x, true)`
    /// against a constant on the next line measures nothing.
    #[test]
    fn a_freshly_created_peer_reads_back_the_shipped_service_defaults() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let store = save_peer(&kp, Some("fresh")).expect("save writes a config");
        let dir = store.parent().unwrap().to_path_buf();
        let cfg = read_config(&dir);

        assert_eq!(
            (cfg.signaling_node, cfg.app_server),
            (DEFAULT_SIGNALING_NODE, DEFAULT_APP_SERVER),
            "a peer created by this app must come up serving what a peer restored by \
             this app comes up serving — the two are one decision",
        );
        assert_eq!(
            cfg.port_mapping, DEFAULT_PORT_MAPPING,
            "port mapping is the flag that reaches past the LAN and must stay opt-in",
        );
        assert!(
            !cfg.port_mapping,
            "and it must stay OFF specifically, whatever the constant says — a default \
             that forwards a port from the internet on first launch is not a default",
        );
        assert!(
            cfg.enabled && cfg.enabled == DEFAULT_ENABLED,
            "a fresh install runs its native peer — the desktop IS that peer",
        );

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    /// Turning a service **off** must survive, or the new default silently
    /// re-enables it on every launch and the toggle appears not to work.
    #[test]
    fn an_explicit_off_outranks_the_new_on_by_default() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        let dir = save_peer(&kp, Some("off")).unwrap().parent().unwrap().to_path_buf();

        assert!(set_signaling_node(&pid, false), "the toggle writes");
        assert!(set_app_server(&pid, false), "the toggle writes");
        assert!(set_enabled(&pid, false), "the toggle writes");

        let cfg = read_config(&dir);
        assert!(!cfg.signaling_node, "an explicit false must not be re-defaulted to true");
        assert!(!cfg.app_server, "an explicit false must not be re-defaulted to true");
        assert!(!cfg.enabled, "a native peer the person switched off stays off at the next launch");

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[test]
    fn save_peer_returns_sqlite_path_under_peer_dir() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let path = save_peer(&kp, Some("X")).expect("save returns sqlite path");
        assert!(path.ends_with("store.db"));
        assert!(path.starts_with(tmp.path()));

        std::env::remove_var("ENTITY_DATA_DIR");
    }
}
