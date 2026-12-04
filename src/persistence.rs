//! Persistence — platform-specific peer storage (browser app layer).
//!
//! Native (spec layout per `GUIDE-PERSISTENCE.md` §1):
//! ```text
//! $ENTITY_DATA_DIR or ~/.entity/peers/{name}/
//!   ├── keypair        ← PEM, restored at startup
//!   ├── config.toml    ← storage_backend, label
//!   └── store.db       ← SQLite tree (when storage_backend = "sqlite")
//! ```
//! WASM: this module persists the **identity (keypair)** as localStorage JSON
//! with hex-encoded seeds. It does **not** touch the tree on either arm.
//!
//! ⚠⚠ **The tree is durable on BOTH arms, and the DEFAULT is Direct.** This
//! paragraph said the opposite until 2026-10-29 — *"durably persisted in Worker
//! mode (the default) … in Direct mode the tree is in-memory only"* — which is
//! the inverse of what ships:
//!
//! * **`Direct` + main-thread IndexedDB is the default**, and it is durable.
//!   [`crate::peers::Peers::idb_checkpoint_for`] is `Some` only for a
//!   Direct/IDB peer, and the boot path keeps its L0 writes through
//!   [`crate::peers::Peers::keep_unscoped`].
//! * **`Worker` + OPFS is OPT-IN** via `?worker=1` — the Worker's journal at
//!   `workers/{peer_id}/`, flush-on-write, owned upstream (`wasm-worker-host`).
//! * The genuinely ephemeral cases are their own named states
//!   ([`crate::storage_durability::BootStorageStatus`]): a multi-tab secondary,
//!   an IDB-unavailable profile, and a `?worker=1` boot whose Worker bootstrap
//!   **failed** (OPFS needs a secure context, so a plain-HTTP LAN origin
//!   downgrades here) — each of which raises a banner.
//!
//! `AGENTS.md` has said *"treat the old 'Worker is the durable default / Direct
//! is ephemeral' framing as superseded"* for some time; a reader of this module
//! got the inverse with no way to detect it from inside the file.
//! (`AUDIT-2026-10-29-b` §8. The earlier F-BOOT-7 correction this replaces was
//! itself a correction of a stale note — third pass on one paragraph.)
//!
//! Apps own persistence I/O. The SDK accepts the loaded set via
//! `Peers::load_persisted`; new peers go through `save_peer`
//! (which synthesizes a directory name from the label or peer-id).

use entity_crypto::Keypair;

use entity_sdk::peer_manager::PersistedPeer;

use crate::peer_mode::PeerMode;

/// App-tier wrapper bundling a `PersistedPeer` with the user-facing
/// mode the peer was created in. The SDK type (`PersistedPeer`)
/// doesn't carry a mode because hosting model is an app concern;
/// modes determine which SDK the peer is loaded into at boot.
///
/// Default mode is `PeerMode::Frontend` for legacy persisted entries
/// that pre-date this field.
pub struct PersistedPeerEntry {
    pub persisted: PersistedPeer,
    pub mode: PeerMode,
}

// ---------------------------------------------------------------------------
// Native persistence (filesystem) — spec layout
// ---------------------------------------------------------------------------

// B-160: the system seed's durable second home.
mod identity_keep;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use std::path::{Path, PathBuf};

    /// Resolve the configuration root. Honors `ENTITY_DATA_DIR` so
    /// tests and ops can redirect without touching `$HOME`.
    fn data_root() -> PathBuf {
        if let Ok(env) = std::env::var("ENTITY_DATA_DIR") {
            if !env.is_empty() {
                return PathBuf::from(env);
            }
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".entity")
    }

    fn peers_dir() -> PathBuf {
        let dir = data_root().join("peers");
        if !dir.exists() {
            std::fs::create_dir_all(&dir).ok();
        }
        dir
    }

    fn legacy_keys_dir() -> PathBuf {
        data_root().join("keys")
    }

    /// The durable **publisher** identity — a stable system keypair under
    /// which this deployment publishes its content sites. Loads
    /// `{data_root}/publish/keypair` (honoring `ENTITY_DATA_DIR`); on first
    /// use it generates a fresh keypair and persists it, so every publish
    /// from this machine (or the same mounted data dir) lands under the same
    /// stable peer-id — the peer-id *is* the site address, so it must not
    /// drift per run.
    ///
    /// This is the native durable analogue of [`wasm::system_seed`], and it
    /// replaces the fixed `DEMO_PUBLISH_SEED` as the publish default: the demo
    /// seed only ever existed to stop the id drifting when there was no
    /// durable identity — now there is one (same load-or-generate pattern as
    /// `save_peer` / `system_seed`).
    ///
    /// Always returns a keypair. If the file exists but is **unreadable**, it
    /// does NOT overwrite it (that would silently drift the published identity
    /// and clobber any chance of recovery) — it logs loudly and falls back to
    /// an ephemeral per-run identity; the resolved peer-id is printed by the
    /// publish flow, so the drift is visible rather than silent.
    pub fn publisher_keypair() -> Keypair {
        publisher_keypair_in(&data_root())
    }

    /// Load-or-generate the publisher keypair under an explicit root — the
    /// testable core of [`publisher_keypair`] (avoids racing the process-global
    /// `ENTITY_DATA_DIR` across parallel tests).
    pub(super) fn publisher_keypair_in(root: &Path) -> Keypair {
        durable_keypair_in(root, "publish")
    }

    /// The **registry** publisher identity — the key that signs `name → peer-id`
    /// bindings (B16). Same load-or-generate contract, a DIFFERENT subdirectory,
    /// and that separation is deliberate: a consumer pins a registry and a
    /// content publisher independently, so one key doing both jobs means
    /// trusting a name-issuer to also be the thing it names. Sharing them takes
    /// an explicit `--identity-seed`.
    pub fn registry_keypair() -> Keypair {
        registry_keypair_in(&data_root())
    }

    pub(super) fn registry_keypair_in(root: &Path) -> Keypair {
        durable_keypair_in(root, "registry")
    }

    /// Load-or-generate a durable keypair under `{root}/{subdir}/keypair`.
    fn durable_keypair_in(root: &Path, subdir: &str) -> Keypair {
        let dir = root.join(subdir);
        let kp_path = dir.join("keypair");
        if kp_path.exists() {
            return match Keypair::load_from_file(&kp_path) {
                Ok(kp) => kp,
                Err(e) => {
                    tracing::error!(
                        error = %e, path = ?kp_path,
                        "publisher keypair exists but failed to load; refusing to overwrite it. \
                         Publishing under an EPHEMERAL identity this run — the site address will drift."
                    );
                    Keypair::generate()
                }
            };
        }
        // First use: generate + persist so the next publish reuses the same id.
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::error!(error = %e, path = ?dir, "failed to create publish dir; publisher identity is ephemeral this run");
            return Keypair::generate();
        }
        let kp = Keypair::generate();
        if let Err(e) = kp.save_to_file(&kp_path) {
            tracing::error!(error = %e, path = ?kp_path, "failed to persist publisher keypair; identity will drift next run");
        } else {
            tracing::info!(peer_id = %kp.peer_id(), path = ?kp_path, "generated durable publisher identity");
        }
        kp
    }

    /// Sanitize a label or peer-id prefix into a filesystem-safe alias.
    /// Lowercases ASCII alnum/`-`/`_`, drops everything else, caps at 32.
    fn sanitize_name(raw: &str) -> String {
        let cleaned: String = raw
            .chars()
            .filter_map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    Some(c.to_ascii_lowercase())
                } else if c.is_whitespace() {
                    Some('-')
                } else {
                    None
                }
            })
            .collect();
        let trimmed = cleaned.trim_matches(|c: char| c == '-' || c == '_').to_string();
        if trimmed.is_empty() {
            "peer".to_string()
        } else {
            trimmed.chars().take(32).collect()
        }
    }

    /// Synthesize a unique directory name. `name = sanitize(label).unwrap_or(peer_id_prefix)`,
    /// suffixed with `-N` if a peer dir already exists for a different peer-id.
    fn synthesize_name(peer_id: &str, label: Option<&str>) -> String {
        let base = match label {
            Some(s) if !s.is_empty() => sanitize_name(s),
            _ => sanitize_name(&peer_id[..peer_id.len().min(8)]),
        };
        let dir = peers_dir();
        // Bare base is fine if the dir doesn't exist or already houses this peer.
        if name_matches_or_free(&dir, &base, peer_id) {
            return base;
        }
        for i in 2.. {
            let candidate = format!("{}-{}", base, i);
            if name_matches_or_free(&dir, &candidate, peer_id) {
                return candidate;
            }
            if i > 100 {
                // Defensive cap — extremely unlikely to fire.
                return format!("{}-{}", base, peer_id);
            }
        }
        unreachable!()
    }

    /// True if `peers/{name}/` is either absent or already holds a
    /// keypair belonging to `expected_peer_id` (same peer, OK to reuse).
    fn name_matches_or_free(parent: &Path, name: &str, expected_peer_id: &str) -> bool {
        let dir = parent.join(name);
        if !dir.exists() {
            return true;
        }
        let kp_path = dir.join("keypair");
        match Keypair::load_from_file(&kp_path) {
            Ok(kp) => kp.peer_id().to_string() == expected_peer_id,
            Err(_) => false,
        }
    }

    /// Find an existing peers/{name}/ directory for the given peer-id.
    fn find_peer_dir_by_id(peer_id: &str) -> Option<PathBuf> {
        let dir = peers_dir();
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let kp_path = path.join("keypair");
            if let Ok(kp) = Keypair::load_from_file(&kp_path) {
                if kp.peer_id().to_string() == peer_id {
                    return Some(path);
                }
            }
        }
        None
    }

    fn write_config(dir: &Path, label: Option<&str>, mode: PeerMode) {
        let body = format!(
            "# entity-browser peer configuration\n\
             # Spec: GUIDE-PERSISTENCE.md §1\n\
             storage_backend = \"sqlite\"\n\
             mode = \"{}\"\n\
             {}\n",
            mode.persist_key(),
            label.map(|l| format!("label = \"{}\"", l.replace('"', "\\\""))).unwrap_or_default(),
        );
        let _ = std::fs::write(dir.join("config.toml"), body);
    }

    /// Parsed `config.toml` — only the fields this app reads today.
    /// Unknown keys are ignored so future spec additions don't break us.
    struct PeerConfigFile {
        storage_backend: String,
        label: Option<String>,
        mode: PeerMode,
    }

    impl Default for PeerConfigFile {
        fn default() -> Self {
            Self {
                storage_backend: "sqlite".into(),
                label: None,
                mode: PeerMode::Frontend,
            }
        }
    }

    fn read_config(dir: &Path) -> PeerConfigFile {
        let body = match std::fs::read_to_string(dir.join("config.toml")) {
            Ok(s) => s,
            Err(_) => return PeerConfigFile::default(),
        };
        let table = match body.parse::<toml::Table>() {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(dir = ?dir, error = %e, "config.toml: parse failed; using defaults");
                return PeerConfigFile::default();
            }
        };
        PeerConfigFile {
            storage_backend: table
                .get("storage_backend")
                .and_then(|v| v.as_str())
                .unwrap_or("sqlite")
                .to_string(),
            label: table
                .get("label")
                .and_then(|v| v.as_str())
                .map(String::from)
                .filter(|s| !s.is_empty()),
            mode: table
                .get("mode")
                .and_then(|v| v.as_str())
                .and_then(PeerMode::from_persist_key)
                .unwrap_or(PeerMode::Frontend),
        }
    }

    /// Default-mode save (Frontend). Kept for callers that don't care
    /// about peer hosting mode (e.g. Tauri backend peer registration).
    pub fn save_peer(peer_id: &str, keypair: &Keypair, label: Option<&str>) {
        save_peer_with_mode(peer_id, keypair, label, PeerMode::Frontend);
    }

    pub fn save_peer_with_mode(
        peer_id_arg: &str,
        keypair: &Keypair,
        label: Option<&str>,
        mode: PeerMode,
    ) {
        let peer_id = keypair.peer_id().to_string();
        // F-BOOT-8: the keypair is authoritative, but the passed id is now a
        // *checked* invariant rather than silently ignored — a mismatch is a
        // caller bug (the WASM twin uses its param, so the contract aligns).
        debug_assert_eq!(
            peer_id_arg, peer_id,
            "save_peer_with_mode: passed peer_id must match the keypair-derived id"
        );
        let name = synthesize_name(&peer_id, label);
        let dir = peers_dir().join(&name);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::error!(peer_id = %peer_id, error = %e, "failed to create peer dir");
            return;
        }
        if let Err(e) = keypair.save_to_file(&dir.join("keypair")) {
            tracing::error!(peer_id = %peer_id, error = %e, "failed to save keypair");
            return;
        }
        write_config(&dir, label, mode);
        tracing::info!(peer_id = %peer_id, name = %name, mode = %mode.persist_key(), "peer saved to {:?}", dir);
    }

    pub fn load_all_peers() -> Vec<PersistedPeer> {
        load_all_peer_entries()
            .into_iter()
            .map(|e| e.persisted)
            .collect()
    }

    /// Every identity this profile holds the authoring key for — the native
    /// half of [`super::wasm::held_keypairs`], and see that one for why the
    /// question has its own function.
    ///
    /// On this arm there is one drawer: `{data_root}/peers/`. The `publish/`
    /// and `registry/` keypairs beside it are deliberately **not** here — they
    /// are publishing identities the CLI signs with, not peers this app runs,
    /// and folding them in would offer to author into a namespace no window is
    /// bound to.
    pub fn held_keypairs() -> Vec<Keypair> {
        load_all_peer_entries()
            .into_iter()
            .map(|e| e.persisted.keypair)
            .collect()
    }

    pub fn load_all_peer_entries() -> Vec<PersistedPeerEntry> {
        // One-shot migration: copy any `keys/{peer_id}.pem` files into
        // the new spec layout before reading.
        migrate_legacy_layout_if_needed();

        let dir = peers_dir();
        let mut peers = Vec::new();
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => return peers,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let kp_path = path.join("keypair");
            let keypair = match Keypair::load_from_file(&kp_path) {
                Ok(kp) => kp,
                Err(e) => {
                    tracing::warn!(path = ?path, error = %e, "skipping peer dir without valid keypair");
                    continue;
                }
            };
            let cfg = read_config(&path);
            let sqlite_path = if cfg.storage_backend == "sqlite" {
                Some(path.join("store.db"))
            } else {
                None
            };
            peers.push(PersistedPeerEntry {
                persisted: PersistedPeer {
                    keypair,
                    label: cfg.label,
                    sqlite_path,
                },
                mode: cfg.mode,
            });
        }
        tracing::info!(count = peers.len(), "loaded persisted peer entries from {:?}", dir);
        peers
    }

    pub fn delete_peer(peer_id: &str) {
        if let Some(dir) = find_peer_dir_by_id(peer_id) {
            if let Err(e) = std::fs::remove_dir_all(&dir) {
                tracing::warn!(peer_id = %peer_id, error = %e, "failed to remove peer dir");
            } else {
                tracing::info!(peer_id = %peer_id, "deleted persisted peer at {:?}", dir);
            }
        } else {
            tracing::debug!(peer_id = %peer_id, "delete_peer: no dir found (already gone?)");
        }
    }

    /// Idempotent migration of the old `keys/{peer_id}.pem(.meta)` layout
    /// into `peers/{name}/{keypair, config.toml}`. Runs once per startup
    /// before `load_all_peers`. Skips peers that already exist in the
    /// new layout (matched by peer-id).
    fn migrate_legacy_layout_if_needed() {
        let legacy = legacy_keys_dir();
        if !legacy.exists() {
            return;
        }
        let entries = match std::fs::read_dir(&legacy) {
            Ok(e) => e,
            Err(_) => return,
        };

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
            // Already migrated? Skip.
            if find_peer_dir_by_id(&pid).is_some() {
                continue;
            }
            // Pull legacy label sidecar.
            let label = std::fs::read_to_string(legacy.join(format!("{}.meta", pid)))
                .ok()
                .filter(|s| !s.is_empty());
            let name = synthesize_name(&pid, label.as_deref());
            let target_dir = peers_dir().join(&name);
            if let Err(e) = std::fs::create_dir_all(&target_dir) {
                tracing::warn!(peer_id = %pid, error = %e, "migrate: mkdir failed");
                continue;
            }
            if let Err(e) = keypair.save_to_file(&target_dir.join("keypair")) {
                tracing::warn!(peer_id = %pid, error = %e, "migrate: save keypair failed");
                continue;
            }
            write_config(&target_dir, label.as_deref(), PeerMode::Frontend);
            migrated += 1;
        }
        if migrated > 0 {
            tracing::info!(count = migrated, "migrated peers from legacy layout");
        }
    }
}

// ---------------------------------------------------------------------------
// WASM persistence (localStorage)
// ---------------------------------------------------------------------------

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;

    const STORAGE_KEY: &str = "entity_peers";
    /// ⛔ B-162: bumped by every write of [`STORAGE_KEY`], and kept with it in
    /// `identity_keep`, so boot can tell which copy of the vault is newer.
    const VAULT_GENERATION_KEY: &str = "entity_peers_generation";
    /// Newline-separated peer-ids whose `workers/{peer_id}/` OPFS
    /// subdirectory still needs deletion. Populated when a Backend(OPFS)
    /// peer is deleted at runtime (the worker holds sync access handles
    /// so we can't remove the dir immediately); drained at next boot
    /// before any worker grabs OPFS handles. See `opfs_cleanup::run_at_boot`.
    const OPFS_TOMBSTONE_KEY: &str = "entity_opfs_tombstones";
    /// Peer-ids whose durable **IndexedDB** database (`entity-peer-{id}`, a
    /// deleted `frontend-idb` peer's store) is pending destruction; drained at
    /// next boot before the peer would be reopened (it won't — it's off the
    /// roster), so `deleteDatabase` is never blocked. See `idb_cleanup::run_at_boot`.
    const IDB_TOMBSTONE_KEY: &str = "entity_idb_tombstones";
    /// Hex-encoded 32-byte seed of the durable **main-thread system peer**
    /// (the IDB-backed Direct/Tauri primary). Distinct from the
    /// `entity_peers` spawn-list: this is the stable identity of the
    /// always-present main-thread peer, generated + persisted on first
    /// boot so the same peer-id — and therefore the same IndexedDB
    /// database — maps across reloads. The embryo of the persistent system
    /// peer (per the persistent-system-peer + durability-substrate design).
    const SYSTEM_SEED_KEY: &str = "entity_system_seed";

    fn get_storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    /// The stable seed for the durable main-thread system peer. Reads the
    /// persisted `entity_system_seed`; on first boot (or if unreadable)
    /// generates a fresh seed and persists it. The returned seed is fed to
    /// [`Keypair::from_seed`] to construct the IDB-backed primary, and the
    /// derived peer-id keys the IndexedDB database name — both stable
    /// across reloads, which is what makes the Direct arm durable.
    ///
    /// Returns `(seed, was_persisted)`. `was_persisted` is `true` when a
    /// seed already existed in localStorage before this boot (a *warm*
    /// identity) and `false` on a first/cold boot or when storage is
    /// unavailable — the boot classifier uses it to decide whether to seed
    /// defaults (cold) or respect an existing durable tree (warm).
    ///
    /// Always returns a seed; if localStorage is unavailable the seed is
    /// fresh-per-session (the IDB store itself will then be the only
    /// durability surface, and an unavailable-storage path is already
    /// surfaced as ephemeral by the boot honesty banner).
    pub fn system_seed() -> ([u8; 32], bool) {
        let storage = get_storage();
        if let Some(storage) = storage.as_ref() {
            if let Ok(Some(hex)) = storage.get_item(SYSTEM_SEED_KEY) {
                if let Some(seed) = vault_codec::hex_to_seed(&hex) {
                    return (remember_system_seed(seed), true);
                }
            }
        }
        // `settle_system_seed` already reconciled with the keep, but could not
        // write localStorage (unavailable): the keep's answer, not a fresh mint.
        if let Some((seed, warm)) = SETTLED_SYSTEM_SEED.with(|c| c.get()) {
            return (remember_system_seed(seed), warm);
        }
        // First boot (or unreadable / malformed): generate + persist so
        // the next boot reconstructs the same identity.
        let seed = Keypair::generate().secret_key_bytes();
        if let Some(storage) = storage.as_ref() {
            if let Err(e) = storage.set_item(SYSTEM_SEED_KEY, &vault_codec::seed_to_hex(&seed)) {
                tracing::warn!(?e, "failed to persist system seed; primary identity will be ephemeral this session");
            }
        }
        (remember_system_seed(seed), false)
    }

    thread_local! {
        /// The system seed **this session is actually running on**, recorded by
        /// [`system_seed`] on every return path.
        ///
        /// ⭐ **A WITNESS, NOT A NOTIFICATION (AP44).** The alternative was a
        /// `remember_system_seed(seed)` call added to `new_wasm` beside the
        /// existing `system_seed()` — a second call site that the next author
        /// who constructs a primary has to know about. Recording inside the
        /// function that *mints* the seed means there is nothing to remember and
        /// no path that can produce a running identity we then fail to recognise.
        ///
        /// It exists because a read-only re-read is **not** an equivalent
        /// answer: when localStorage is unavailable `system_seed` returns a
        /// fresh per-session seed that is never persisted, so re-reading would
        /// report that we do not hold the key for the peer we are at that moment
        /// running as. That is the same reasoning `EntityApp::webrtc_seed`
        /// already carries for the carrier identity, one consumer over.
        static SESSION_SYSTEM_SEED: std::cell::Cell<Option<[u8; 32]>> =
            const { std::cell::Cell::new(None) };
    }

    thread_local! {
        /// What [`settle_system_seed`] decided, for a [`system_seed`] that finds
        /// no localStorage to read it from.
        static SETTLED_SYSTEM_SEED: std::cell::Cell<Option<([u8; 32], bool)>> =
            const { std::cell::Cell::new(None) };
    }

    /// ⛔ **B-160. Run once at boot, before anything reads the seed**: reconcile
    /// `localStorage` with the seed's durable keep (`identity_keep`), minting
    /// and keeping one on a fresh profile. Afterwards `localStorage` holds the
    /// settled seed, so every synchronous [`system_seed`] read agrees with it.
    /// On an unreachable keep it changes nothing, and boot runs as before.
    pub async fn settle_system_seed() {
        let storage = get_storage();
        let local = storage
            .as_ref()
            .and_then(|s| s.get_item(SYSTEM_SEED_KEY).ok().flatten())
            .and_then(|hex| vault_codec::hex_to_seed(&hex));
        let Some((seed, warm)) = super::identity_keep::wasm::settle(local).await else {
            return;
        };
        SETTLED_SYSTEM_SEED.with(|c| c.set(Some((seed, warm))));
        if local != Some(seed) {
            if let Some(storage) = storage.as_ref() {
                if let Err(e) = storage.set_item(SYSTEM_SEED_KEY, &vault_codec::seed_to_hex(&seed)) {
                    tracing::warn!(?e, "identity keep: could not write the settled seed to localStorage");
                }
            }
        }
    }

    fn remember_system_seed(seed: [u8; 32]) -> [u8; 32] {
        SESSION_SYSTEM_SEED.with(|c| c.set(Some(seed)));
        seed
    }


    /// Every identity this profile holds the **authoring key** for.
    ///
    /// ⭐⭐ **THERE ARE TWO DRAWERS AND THE PROFILE'S OWN PEER IS IN THE SECOND
    /// ONE.** `entity_peers` (the vault) is the *spawn list* — the peers a
    /// person explicitly created — and [`SYSTEM_SEED_KEY`]'s own doc comment
    /// says it is *"distinct from the `entity_peers` spawn-list"*. The
    /// always-present main-thread system peer, which is the peer every window is
    /// bound to on a default profile, lives **only** in the second. So a
    /// key-holding question answered by reading the vault alone returns `None`
    /// for the one identity the app is definitionally running as, and the
    /// surface that asked reports *"this profile does not hold its key"* about a
    /// key that is in localStorage and in memory and signing right now.
    ///
    /// This is the single answer to *"may I author as this peer"*. Ask it here
    /// rather than enumerating a drawer at a call site: a third durable identity
    /// added tomorrow is one row in this function, not a sweep of every surface
    /// that authors.
    ///
    /// Deduplicated by derived peer-id, and the id is **derived from the key**
    /// rather than read from the stored field — `roster::spawn_list_derived`'s
    /// rule, because the two can drift.
    pub fn held_keypairs() -> Vec<Keypair> {
        let mut out: Vec<Keypair> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut push = |kp: Keypair| {
            if seen.insert(kp.peer_id().to_string()) {
                out.push(kp);
            }
        };

        // Drawer 2 first: the system peer is the one a window is bound to by
        // default, so the common answer is the first comparison rather than the
        // last.
        if let Some(seed) = SESSION_SYSTEM_SEED.with(|c| c.get()) {
            push(Keypair::from_seed(seed));
        } else if let Some(hex) = get_storage().and_then(|s| s.get_item(SYSTEM_SEED_KEY).ok().flatten())
        {
            // Nothing has minted a seed in this session yet (a caller running
            // before boot's construction). A persisted seed is still an identity
            // we hold; an absent one is NOT generated here, because minting an
            // identity is boot's act and a predicate must not have that effect.
            if let Some(seed) = vault_codec::hex_to_seed(&hex) {
                push(Keypair::from_seed(seed));
            }
        }

        for entry in load_all_peer_entries() {
            push(entry.persisted.keypair);
        }
        out
    }

    /// The IDB-durable system peer's id, for the Direct/IDB multi-tab
    /// Web-Lock key. Derives from `entity_system_seed`, **generating +
    /// persisting it on a fresh profile** (via [`system_seed`]) so even tab 1's
    /// FIRST boot acquires the lock.
    ///
    /// A read-only variant would return `None` on a fresh profile, leaving
    /// tab 1 lock-less for its *entire* first session — and because IDB (unlike
    /// OPFS sync access handles) has **no exclusivity backstop**, a second tab
    /// opened in that window would then ALSO open the same db `entity-peer-{id}`
    /// and race (silent last-writer-wins corruption). Generating here closes
    /// that window: tab 1 acquires the lock immediately, so any later tab finds
    /// it held → secondary.
    ///
    /// Idempotent with `system_seed()` / `new_wasm`, which read the same
    /// persisted seed. The derived id matches the IDB db name `entity-peer-{id}`
    /// (see `app::EntityApp::new_wasm`), so the lock protects exactly the
    /// contended database. Computable synchronously (localStorage) before IDB
    /// opens → "elect-then-open". (If localStorage is unavailable, `system_seed`
    /// yields a fresh per-session seed → a unique id/db per tab → no contention
    /// to guard anyway; the lock-key/db-name then differ within one boot, a
    /// benign degradation folded into the Phase-2 seed-threading cleanup.)
    pub fn system_seed_id() -> String {
        let (seed, _was_persisted) = system_seed();
        Keypair::from_seed(seed).peer_id().to_string()
    }

    /// localStorage flag marking the one-time roster backfill (set A →
    /// the authoritative `system/roster/` tree) as done. A flag — NOT a
    /// tree read — is the gate precisely because the Worker sync mirror
    /// returns the (unwatched) roster prefix as silently empty
    /// (`feedback_worker_cache_get_needs_subscription`), so an "is the
    /// roster empty?" tree read would re-trigger the bulk backfill every
    /// boot, violating model invariant 2 (no bulk re-save). Only set after
    /// a successful durable flush on a durable arm (see `boot_load`).
    ///
    /// **Keyed per system-peer-id** (`entity_roster_migrated:{sys}`). The
    /// roster lives on the *system peer*, whose id DIFFERS by arm today
    /// (Shape 1: Direct/IDB uses the `entity_system_seed` id; the Worker arm
    /// uses the set-A primary id) — so each arm has its own roster on its own
    /// prefix. A single global flag let a Direct boot suppress the Worker
    /// arm's never-run backfill, leaving the Worker roster empty-but-"migrated"
    /// → a permanent false `reconcile DRIFT` (every set-A peer reported
    /// missing). Per-arm keying makes each arm back-fill + reconcile its own
    /// roster independently. (The legacy global `entity_roster_migrated` key is
    /// left orphaned; a one-time re-backfill on the new key is idempotent —
    /// content-addressed re-puts.)
    const ROSTER_MIGRATED_KEY: &str = "entity_roster_migrated";

    fn roster_migrated_key(system_peer_id: &str) -> String {
        format!("{ROSTER_MIGRATED_KEY}:{system_peer_id}")
    }

    pub fn roster_migration_done(system_peer_id: &str) -> bool {
        let key = roster_migrated_key(system_peer_id);
        get_storage()
            .and_then(|s| s.get_item(&key).ok().flatten())
            .as_deref()
            == Some("1")
    }

    pub fn mark_roster_migration_done(system_peer_id: &str) {
        let key = roster_migrated_key(system_peer_id);
        if let Some(storage) = get_storage() {
            if let Err(e) = storage.set_item(&key, "1") {
                tracing::warn!(?e, "failed to persist roster-migrated flag");
            }
        }
    }

    // The 32-byte-seed hex codec and the `entity_peers` vault (de)serializer —
    // including its schema-version marker — now live in `crate::vault_codec`
    // (native-testable; the browser localStorage I/O below stays wasm-gated).
    // MIGRATION INVARIANT (MAP §8): the vault format is versioned — changing it
    // is a migration (bump `vault_codec::VAULT_VERSION` + add a parse branch),
    // never a silent edit.
    use crate::vault_codec::{self, VaultEntry};

    /// Save (or update) a peer entry. The first call site of a new
    /// peer should use [`save_peer_with_mode`]; this entrypoint exists
    /// so legacy code paths that don't know about modes (Tauri backend
    /// peer registration, etc.) keep working — defaults to Frontend.
    pub fn save_peer(peer_id: &str, keypair: &Keypair, label: Option<&str>) {
        save_peer_with_mode(peer_id, keypair, label, PeerMode::Frontend);
    }

    pub fn save_peer_with_mode(
        peer_id: &str,
        keypair: &Keypair,
        label: Option<&str>,
        mode: PeerMode,
    ) {
        let Some(storage) = get_storage() else { return };
        let existing = storage.get_item(STORAGE_KEY).ok().flatten().unwrap_or_default();
        let (_version, mut entries) = vault_codec::parse(&existing);
        // Remove existing entry for this peer_id (update). If the peer
        // already had a different mode persisted, this overrides it —
        // we never want two records for the same peer.
        entries.retain(|e| e.peer_id != peer_id);
        entries.push(VaultEntry {
            peer_id: peer_id.to_string(),
            seed: keypair.secret_key_bytes(),
            label: label.map(String::from),
            mode,
        });
        storage.set_item(STORAGE_KEY, &vault_codec::serialize(&entries)).ok();
        vault_written(&storage);
        tracing::info!(peer_id = %peer_id, mode = %mode.persist_key(), "keypair saved to localStorage");
    }

    /// `localStorage`'s vault and its generation (`0` when it has none).
    fn local_vault() -> (u64, String) {
        let Some(storage) = get_storage() else { return (0, String::new()) };
        let generation = storage
            .get_item(VAULT_GENERATION_KEY)
            .ok()
            .flatten()
            .and_then(|g| g.trim().parse().ok())
            .unwrap_or(0);
        (generation, storage.get_item(STORAGE_KEY).ok().flatten().unwrap_or_default())
    }

    /// After every vault write: bump the generation, and keep the vault by a
    /// strict commit, in the background. A caller that must not go on before
    /// the key is on disk awaits [`keep_peer_vault`] as well.
    fn vault_written(storage: &web_sys::Storage) {
        let next = local_vault().0 + 1;
        storage.set_item(VAULT_GENERATION_KEY, &next.to_string()).ok();
        wasm_bindgen_futures::spawn_local(async {
            if let Err(e) = keep_peer_vault().await {
                tracing::warn!(error = %e, "identity keep: could not keep the peer vault; it is in localStorage only");
            }
        });
    }

    /// ⛔ **B-162: the vault, kept by a strict commit.** Awaited by a create
    /// before it builds anything named from the new key, so a crash can never
    /// keep a peer's database and lose the key that opens it.
    pub async fn keep_peer_vault() -> Result<(), String> {
        super::identity_keep::wasm::keep_vault(local_vault).await
    }

    /// ⛔ **B-162. Run once at boot, before anything reads the vault**:
    /// reconcile `localStorage`'s vault with its keep, the newer generation
    /// winning. On an unreachable keep it changes nothing.
    pub async fn settle_peer_vault() {
        let Some((generation, vault)) = super::identity_keep::wasm::settle_vault(local_vault()).await else {
            return;
        };
        let Some(storage) = get_storage() else { return };
        if storage.set_item(STORAGE_KEY, &vault).is_err()
            || storage.set_item(VAULT_GENERATION_KEY, &generation.to_string()).is_err()
        {
            tracing::warn!("identity keep: could not restore the peer vault to localStorage");
        }
    }

    /// Legacy loader — returns `PersistedPeer` only, dropping mode
    /// info. Kept for parity with the native module's public surface;
    /// WASM bootstrap paths now use [`load_all_peer_entries`] so they
    /// can dispatch per-peer mode. `dead_code` allowed because nothing
    /// in WASM calls it today; the symbol is part of the cross-target
    /// API surface.
    #[allow(dead_code)]
    pub fn load_all_peers() -> Vec<PersistedPeer> {
        load_all_peer_entries()
            .into_iter()
            .map(|e| e.persisted)
            .collect()
    }

    /// The raw persisted-vault string (empty when absent). The cheap
    /// change probe [`super::peer_modes`] keys its cache on — a
    /// localStorage `getItem` is an in-process map read, so per-frame
    /// callers can compare this instead of re-parsing + re-deriving
    /// keypairs every frame.
    pub fn raw_vault_string() -> String {
        get_storage()
            .and_then(|s| s.get_item(STORAGE_KEY).ok().flatten())
            .unwrap_or_default()
    }

    pub fn load_all_peer_entries() -> Vec<PersistedPeerEntry> {
        let data = raw_vault_string();
        let (_version, entries) = vault_codec::parse(&data);
        let result: Vec<_> = entries.into_iter()
            .map(|e| PersistedPeerEntry {
                persisted: PersistedPeer {
                    keypair: Keypair::from_seed(e.seed),
                    label: e.label,
                    sqlite_path: None,
                },
                mode: e.mode,
            })
            .collect();
        // Event-driven callers only (boot paths, lifecycle ops, and
        // `peer_modes` on a vault CHANGE — its cache absorbs the frame
        // loop), so this line marks real vault activity, not frames.
        tracing::debug!(count = result.len(), "loaded persisted peer entries from localStorage");
        result
    }

    // `primary_peer_id_for_boot` was the old per-arm multi-tab key (the
    // first Frontend entry's seed-derived id). The election now keys on the
    // system-seed id uniformly across both arms (`system_seed_id`, design
    // §9 step 2 / main.rs), so it was removed to avoid a second,
    // drift-prone key. The seed-derived-id discipline it carried lives on in
    // `system_seed_id` and `delete_peer` below.

    pub fn delete_peer(peer_id: &str) {
        let Some(storage) = get_storage() else { return };
        let existing = storage.get_item(STORAGE_KEY).ok().flatten().unwrap_or_default();
        let (_version, mut entries) = vault_codec::parse(&existing);
        let before = entries.len();
        // Match on the AUTHORITATIVE identity — the seed-derived peer_id —
        // not the stored `peer_id` field. Everything downstream
        // (`load_all_peer_entries`, the boot worker's InitParams, the Peers
        // window rows, hence the `peer_id` handed to this function) keys a
        // peer by `Keypair::from_seed(seed).peer_id()`, NOT by the stored
        // field. If the two ever disagree (identity/format drift across
        // app versions, or a record written before the field matched the
        // seed), a field-only match silently removes NOTHING — Delete logs
        // success, the row vanishes via the registry self-heal, and the
        // peer RESURRECTS on the next boot (it was never removed from
        // localStorage). That is the "delete doesn't stick" failure. Match
        // the derived id first, keep the field as a defensive fallback.
        entries.retain(|e| {
            let derived = Keypair::from_seed(e.seed).peer_id().to_string();
            derived != peer_id && e.peer_id != peer_id
        });
        let removed = before - entries.len();
        storage.set_item(STORAGE_KEY, &vault_codec::serialize(&entries)).ok();
        vault_written(&storage);
        if removed == 0 {
            // Surface a no-op delete (D13 silence-is-the-enemy): a click
            // that removes nothing is a bug we want loud, not swallowed.
            tracing::warn!(
                peer_id = %peer_id,
                "delete_peer: NO localStorage entry matched (neither derived id \
                 nor stored field) — peer will resurrect on reload"
            );
        } else {
            tracing::info!(peer_id = %peer_id, removed, "deleted persisted keypair from localStorage");
        }
    }

    /// Mark a peer's OPFS subdirectory for cleanup at the next boot.
    /// We can't remove the dir immediately when the user clicks Delete
    /// because the peer's dedicated worker is still alive holding sync
    /// access handles on the journal files; the upstream
    /// `WorkerProxy` doesn't expose `terminate()`. Boot-time cleanup
    /// runs before any worker grabs handles, so it's race-free.
    pub fn mark_opfs_for_cleanup(peer_id: &str) {
        let Some(storage) = get_storage() else { return };
        let existing = storage
            .get_item(OPFS_TOMBSTONE_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        // De-dup: if the peer-id is already pending cleanup, don't add it again.
        if existing.lines().any(|l| l == peer_id) {
            return;
        }
        let next = if existing.is_empty() {
            peer_id.to_string()
        } else {
            format!("{existing}\n{peer_id}")
        };
        storage.set_item(OPFS_TOMBSTONE_KEY, &next).ok();
        tracing::info!(peer_id = %peer_id, "OPFS subdir marked for boot-time cleanup");
    }

    pub fn load_opfs_tombstones() -> Vec<String> {
        let Some(storage) = get_storage() else { return Vec::new() };
        let data = storage
            .get_item(OPFS_TOMBSTONE_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        data.lines()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }

    /// Replace the tombstone set. Pass an empty slice to clear it after
    /// a fully-successful cleanup pass, or a smaller slice if some
    /// removals failed and should be retried on a later boot.
    pub fn set_opfs_tombstones(remaining: &[String]) {
        let Some(storage) = get_storage() else { return };
        if remaining.is_empty() {
            storage.remove_item(OPFS_TOMBSTONE_KEY).ok();
        } else {
            storage.set_item(OPFS_TOMBSTONE_KEY, &remaining.join("\n")).ok();
        }
    }

    /// Mark a deleted `frontend-idb` peer's IndexedDB database
    /// (`entity-peer-{peer_id}`) for destruction at the next boot. We defer
    /// (like OPFS) so the deletion runs at the one point no connection is held:
    /// the peer is removed from the roster/vault synchronously here, so on the
    /// next boot it is never rehydrated, its db never reopened, and
    /// `deleteDatabase` cannot be blocked by an open connection.
    pub fn mark_idb_for_cleanup(peer_id: &str) {
        let Some(storage) = get_storage() else { return };
        let existing = storage
            .get_item(IDB_TOMBSTONE_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        if existing.lines().any(|l| l == peer_id) {
            return;
        }
        let next = if existing.is_empty() {
            peer_id.to_string()
        } else {
            format!("{existing}\n{peer_id}")
        };
        storage.set_item(IDB_TOMBSTONE_KEY, &next).ok();
        tracing::info!(peer_id = %peer_id, "IDB database marked for boot-time cleanup");
    }

    pub fn load_idb_tombstones() -> Vec<String> {
        let Some(storage) = get_storage() else { return Vec::new() };
        let data = storage
            .get_item(IDB_TOMBSTONE_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        data.lines()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }

    /// Replace the IDB tombstone set (empty slice clears it after a fully
    /// successful pass; a smaller slice keeps failed ids for the next boot).
    pub fn set_idb_tombstones(remaining: &[String]) {
        let Some(storage) = get_storage() else { return };
        if remaining.is_empty() {
            storage.remove_item(IDB_TOMBSTONE_KEY).ok();
        } else {
            storage.set_item(IDB_TOMBSTONE_KEY, &remaining.join("\n")).ok();
        }
    }
}

thread_local! {
    /// The **ephemeral primary** this session is running as, when it is
    /// running as one — recorded by whoever mints it.
    ///
    /// ⭐⭐ **A THIRD IDENTITY, IN NO DRAWER, AND IT IS THE ONE A SECOND TAB
    /// RUNS AS.** [`held_keypairs`] knows two drawers and both are
    /// *durable*: the system seed and the `entity_peers` vault. The three
    /// ephemeral `BootStorageStatus` arms — multi-tab secondary, IDB
    /// unavailable, Worker→Direct downgrade — build their primary from a
    /// keypair generated **inside the SDK constructor**, which is persisted
    /// nowhere and returned to nobody. So the session holds that key in
    /// memory and signs with it, while every storage-shaped lookup correctly
    /// answers *"we do not hold it"* — and the composer told a person, in a
    /// second tab, that their own profile did not hold its own key.
    ///
    /// It is deliberately **not** folded into `held_keypairs`, because that
    /// function answers *"which identities did this profile save"* and the
    /// honest answer for this one is *none*. It is a separate slot, not a
    /// lesser one: what the separation buys is that a surface can say
    /// **temporary** rather than **missing** (AP40), and that a durable key
    /// still outranks it when both name one peer.
    ///
    /// ⭐⭐ **THE KEY, NOT ONLY THE ID — and the first cut of this slot held
    /// the id on the reasoning that *"a slot holding a signing key is a slot
    /// somebody eventually signs with"*.** True, and it is the wrong thing to
    /// be protecting against: this session **is** that peer, signs every
    /// message it sends with this key, and holds it in the SDK regardless. The
    /// id-only slot bought no safety at all — the key is in the process either
    /// way — and cost the one thing the identity is for. *Persistence is not
    /// permission:* an ephemeral tree is still this peer's tree, and writing
    /// an entry into it is the publish (see [`crate::feed_compose`]).
    static SESSION_EPHEMERAL_PRIMARY: std::cell::RefCell<Option<Keypair>> =
        const { std::cell::RefCell::new(None) };
}

/// Record the per-session primary identity — call this at the **mint**, not
/// beside it.
///
/// A witness, not a notification (AP44): the one caller is the expression that
/// generates the keypair, so a future ephemeral construction path cannot be
/// added without going through it. There is no durable write — persisting this
/// identity is exactly what the ephemeral arms must not do, and that is the
/// whole of what *ephemeral* means here.
pub fn remember_ephemeral_identity(keypair: &Keypair) {
    let held = keypair.clone_inner();
    SESSION_EPHEMERAL_PRIMARY.with(|c| *c.borrow_mut() = Some(held));
}

/// The per-session primary identity, or `None` when this session's primary is a
/// durable one.
///
/// **Derived from the key**, never stored beside it — `roster::spawn_list_derived`'s
/// rule, because an id read from anywhere but the key can drift from it.
///
/// `None` is the **common** answer and means *this session did not mint an
/// identity* — never *we could not tell*, because the only thing that fills the
/// slot is the mint itself.
pub fn ephemeral_identity() -> Option<String> {
    SESSION_EPHEMERAL_PRIMARY.with(|c| c.borrow().as_ref().map(|kp| kp.peer_id().to_string()))
}

/// The per-session primary's signing key.
///
/// Separate from [`ephemeral_identity`] so a caller that only needs to
/// *recognise* the identity does not take a key it has no use for — but it is
/// available, because the peer this session runs as may author in its own tree.
pub fn ephemeral_keypair() -> Option<Keypair> {
    SESSION_EPHEMERAL_PRIMARY.with(|c| c.borrow().as_ref().map(|kp| kp.clone_inner()))
}

/// Test-only: drive the witness directly.
///
/// The real filler is `EntityApp::ephemeral_primary`, which is
/// `cfg(target_arch = "wasm32")` — so without this the `SessionOnly` arm of
/// [`crate::feed_compose::authoring_key`] is reachable from no native test, and
/// the lookup would be exactly the untested half that the pure decision was
/// split out to protect. Clearing is part of it: a thread-local that only ever
/// fills makes test order significant.
///
/// Takes the **keypair**, not an id, so a test cannot construct a session
/// identity that could not have been minted — the arm authors, and an arm that
/// authors needs a key to do it with.
#[cfg(test)]
pub fn set_ephemeral_identity_for_test(keypair: Option<&Keypair>) {
    SESSION_EPHEMERAL_PRIMARY
        .with(|c| *c.borrow_mut() = keypair.map(entity_crypto::Keypair::clone_inner));
}

// ---------------------------------------------------------------------------
// Public API — delegates to platform module
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
pub use native::{save_peer, save_peer_with_mode, load_all_peers, load_all_peer_entries, delete_peer, publisher_keypair, registry_keypair, held_keypairs};

#[cfg(target_arch = "wasm32")]
pub use wasm::{
    save_peer, save_peer_with_mode, load_all_peer_entries, delete_peer, held_keypairs,
    mark_opfs_for_cleanup, load_opfs_tombstones, set_opfs_tombstones,
    mark_idb_for_cleanup, load_idb_tombstones, set_idb_tombstones,
    system_seed, system_seed_id, settle_system_seed, settle_peer_vault, keep_peer_vault,
    roster_migration_done, mark_roster_migration_done,
};

/// Authoritative hosted-peer mode map (`peer_id` → [`PeerMode`]) from
/// the persisted store.
///
/// This is the *only* reliable runtime source for a backend peer's
/// memory-vs-OPFS mode: `PeerMetadata` doesn't carry it, and the old
/// code inferred it from the `persisted` flag — a flat
/// misrepresentation (a persisted backend-*memory* peer is not OPFS,
/// and a backend peer's `metadata.persisted` is never set true, so
/// every backend peer rendered as "memory"). Callers build this once
/// and resolve roles against it.
///
/// [`PeerMode`]: crate::peer_mode::PeerMode
///
/// **Frame-safe:** `peer_registry.sync()` calls this at the end of every
/// frame (the peer-membership reactivity mechanism), so on wasm the map is
/// memoized against the raw vault string — an unchanged vault costs one
/// localStorage `getItem` + string compare; the parse, the per-entry
/// Ed25519 `Keypair::from_seed`, and the load log run only when the vault
/// actually changed (this tab or another). Native (tests/tools, no frame
/// loop) stays uncached.
pub fn peer_modes() -> std::collections::HashMap<String, crate::peer_mode::PeerMode> {
    let derive = || {
        load_all_peer_entries()
            .into_iter()
            .map(|e| (e.persisted.keypair.peer_id().to_string(), e.mode))
            .collect::<std::collections::HashMap<_, _>>()
    };
    #[cfg(target_arch = "wasm32")]
    {
        use std::cell::RefCell;
        type Cached = (String, std::collections::HashMap<String, crate::peer_mode::PeerMode>);
        thread_local! {
            static CACHE: RefCell<Option<Cached>> = const { RefCell::new(None) };
        }
        let raw = wasm::raw_vault_string();
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            match c.as_ref() {
                Some((cached_raw, map)) if *cached_raw == raw => map.clone(),
                _ => {
                    let map = derive();
                    *c = Some((raw, map.clone()));
                    map
                }
            }
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    derive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_peer_round_trip() {
        let kp = Keypair::generate();
        let seed = kp.secret_key_bytes();
        let pid = kp.peer_id().to_string();
        let restored = Keypair::from_seed(seed);
        assert_eq!(restored.peer_id().to_string(), pid);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_save_load_delete() {
        let dir = tempfile::tempdir().unwrap();
        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        let path = dir.path().join(&pid);

        kp.save_to_file(&path).unwrap();
        assert!(path.exists());

        let loaded = Keypair::load_from_file(&path).unwrap();
        assert_eq!(loaded.peer_id().to_string(), pid);

        std::fs::remove_file(&path).ok();
        assert!(!path.exists());
    }

    /// The durable publisher identity: first call generates + persists it,
    /// the second call under the same root reloads the SAME peer-id (a stable
    /// site address across runs — the whole point vs. the old fixed demo seed).
    /// A fresh root yields a different identity.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn publisher_keypair_is_generated_then_stable() {
        let tmp = tempfile::tempdir().unwrap();
        let first = native::publisher_keypair_in(tmp.path());
        assert!(tmp.path().join("publish").join("keypair").exists());

        let again = native::publisher_keypair_in(tmp.path());
        assert_eq!(
            first.peer_id().to_string(),
            again.peer_id().to_string(),
            "publisher identity must be stable across runs under the same data dir"
        );

        let other = tempfile::tempdir().unwrap();
        let elsewhere = native::publisher_keypair_in(other.path());
        assert_ne!(
            first.peer_id().to_string(),
            elsewhere.peer_id().to_string(),
            "a different data dir must yield its own publisher identity"
        );
    }

    // -------------------------------------------------------------------
    // Spec-layout tests (native only). All filesystem-touching tests
    // serialize on ENV_LOCK so the ENTITY_DATA_DIR override doesn't race
    // across cargo's parallel test threads.
    //
    // **THE LOCK ONLY BINDS WHOEVER TAKES IT, AND THAT IS THE TRAP.** It
    // serializes the *writers* in this module against each other; every test
    // elsewhere in the binary that READS `ENTITY_DATA_DIR` — `data_root()`,
    // `publisher_keypair()`, `registry_keypair()` — runs on a parallel thread
    // and sees whatever this module last set, including the window between
    // `set_var` and `remove_var` where it points at a `tempfile::tempdir()`
    // that is about to be deleted. Cargo runs tests as threads in ONE process,
    // so an env var is genuinely shared state and a module-private mutex is a
    // partial fix wearing a comment that reads like a total one. (Rust made
    // `set_var` `unsafe` in the 2024 edition for exactly this.)
    //
    // Concretely: a publish test's `--verify` resolving its identity through a
    // swapped-out data root looks under a peer-id nothing was written for,
    // finds an empty tree, and — until `an_empty_tree_is_not_a_clean_tree` —
    // reported that clean. That is how a real `--verify` hole first showed up
    // as an intermittent test failure.
    //
    // Left as a module-private lock deliberately rather than promoted to a
    // crate-wide one: the durable fix is that nothing outside this module reads
    // the env var during tests, and the publish path already takes explicit
    // roots (`publisher_keypair_in`) precisely so it does not have to. If you
    // add a test here, keep the tempdir alive for the whole critical section;
    // if you add one that READS the data root elsewhere, give it an explicit
    // root rather than reaching for this lock.
    // -------------------------------------------------------------------

    #[cfg(not(target_arch = "wasm32"))]
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn save_load_round_trip_in_spec_layout() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        save_peer(&pid, &kp, Some("My Peer"));

        let loaded = load_all_peers();
        assert_eq!(loaded.len(), 1);
        let p = &loaded[0];
        assert_eq!(p.keypair.peer_id().to_string(), pid);
        assert_eq!(p.label.as_deref(), Some("My Peer"));
        // Spec layout writes config.toml with storage_backend=sqlite by
        // default, so sqlite_path is populated on load.
        let store_db = p.sqlite_path.as_ref().expect("sqlite_path expected");
        assert!(store_db.ends_with("store.db"));

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn save_with_mode_round_trip_in_spec_layout() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp_a = Keypair::generate();
        let kp_b = Keypair::generate();
        let pid_a = kp_a.peer_id().to_string();
        let pid_b = kp_b.peer_id().to_string();
        save_peer_with_mode(&pid_a, &kp_a, Some("Front"), PeerMode::Frontend);
        save_peer_with_mode(&pid_b, &kp_b, Some("Back"), PeerMode::BackendOpfs);

        let entries = load_all_peer_entries();
        assert_eq!(entries.len(), 2);
        let by_id: std::collections::HashMap<_, _> = entries
            .iter()
            .map(|e| (e.persisted.keypair.peer_id().to_string(), e.mode))
            .collect();
        assert_eq!(by_id.get(&pid_a), Some(&PeerMode::Frontend));
        assert_eq!(by_id.get(&pid_b), Some(&PeerMode::BackendOpfs));

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn legacy_config_without_mode_defaults_to_frontend() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        // Write a peer dir with a pre-Stage-2C config.toml (no `mode`).
        let dir = tmp.path().join("peers").join("legacy");
        std::fs::create_dir_all(&dir).unwrap();
        let kp = Keypair::generate();
        kp.save_to_file(&dir.join("keypair")).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "storage_backend = \"sqlite\"\nlabel = \"Legacy\"\n",
        )
        .unwrap();

        let entries = load_all_peer_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].mode, PeerMode::Frontend);
        assert_eq!(entries[0].persisted.label.as_deref(), Some("Legacy"));

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn delete_removes_peer_directory() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        save_peer(&pid, &kp, None);
        assert_eq!(load_all_peers().len(), 1);

        delete_peer(&pid);
        assert_eq!(load_all_peers().len(), 0);

        std::env::remove_var("ENTITY_DATA_DIR");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn migrates_legacy_keys_layout() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("ENTITY_DATA_DIR", tmp.path());

        // Seed the legacy layout: keys/{peer_id}.pem (or just `peer_id`)
        // plus an optional .meta sidecar — matches what the pre-migration
        // save_peer wrote.
        let legacy_dir = tmp.path().join("keys");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        let kp = Keypair::generate();
        let pid = kp.peer_id().to_string();
        kp.save_to_file(&legacy_dir.join(&pid)).unwrap();
        std::fs::write(legacy_dir.join(format!("{}.meta", pid)), "Legacy Peer").unwrap();

        // load_all_peers triggers the migration.
        let peers = load_all_peers();
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].keypair.peer_id().to_string(), pid);
        assert_eq!(peers[0].label.as_deref(), Some("Legacy Peer"));
        assert!(peers[0].sqlite_path.is_some(), "migrated peer defaults to sqlite backend");

        // Re-running is idempotent (no duplicate dirs).
        assert_eq!(load_all_peers().len(), 1);

        std::env::remove_var("ENTITY_DATA_DIR");
    }
}

// ---------------------------------------------------------------------------
// The IndexedDB store's options (`B-153` P2c-2, `DESIGN-2026-11-15-b`)
// ---------------------------------------------------------------------------

/// `sessionStorage` key: how many times, in this tab, a reader asked the store
/// synchronously for a large body it keeps on disk. It survives a reload, so a
/// gate reading it after any boot sees every page of the session before it.
pub const SYNC_LARGE_GETS_KEY: &str = "entity.store.sync_large_gets";
/// `sessionStorage` key: the entity type of the last such read — who asked.
pub const SYNC_LARGE_GETS_LAST_KEY: &str = "entity.store.sync_large_gets.last";

/// Set the IndexedDB store's options before any peer opens one.
///
/// - `?storecache=<MiB>` bounds the cold-body cache (default
///   `entity_store::idb::DEFAULT_CACHE_BYTES`). ⚠ A tuning and test affordance,
///   not a setting a person is told about — `0` makes every synchronous read of
///   a large body a miss, which is how a missed reader is made to show.
/// - The one-time header-index build of an existing profile reports on the boot
///   screen, because it reads every stored body once and can take a while.
/// - Every synchronous read of a large body is counted in `sessionStorage`
///   (`SYNC_LARGE_GETS_KEY`) as it happens: such a reader should `load`.
#[cfg(target_arch = "wasm32")]
pub fn configure_idb_store() {
    use entity_store::idb;
    let mut options = idb::IdbOptions::default();
    let search = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    let query = |name: &str| {
        search
            .trim_start_matches('?')
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .and_then(|v| v.parse::<u64>().ok())
    };
    if let Some(mib) = query("storecache") {
        options.cache_bytes = mib * 1024 * 1024;
        tracing::warn!(cache_mib = mib, "store: ?storecache is set (a tuning and test affordance)");
    }
    // The bound on unsaved bytes: `?storequeue=<MiB>` (a test affordance, `0`
    // is off) over the device's own choice (`unsaved_limit`).
    let limit_mib = query("storequeue").unwrap_or_else(unsaved_limit::chosen_mib);
    unsaved_limit::applied(limit_mib);
    if limit_mib > 0 {
        options.unsaved_limit_bytes = Some(limit_mib * 1024 * 1024);
        tracing::info!(limit_mib, "store: unsaved changes are bounded in memory");
    }
    idb::set_default_options(options);
    idb::set_index_progress_hook(|done, total| {
        crate::boot_progress::step(&format!("Updating storage: {done} of {total}"));
    });
    idb::set_sync_large_get_hook(|header| {
        let Some(store) = web_sys::window().and_then(|w| w.session_storage().ok().flatten()) else {
            return;
        };
        let n = store
            .get_item(SYNC_LARGE_GETS_KEY)
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let _ = store.set_item(SYNC_LARGE_GETS_KEY, &(n + 1).to_string());
        let _ = store.set_item(SYNC_LARGE_GETS_LAST_KEY, &header.entity_type);
    });
}

/// ⭐ **How much unsaved data may wait in memory for the disk** — a setting of
/// this DEVICE, not of any peer (`DESIGN-2026-11-16-b` §1, back-pressure; gate 5).
///
/// - **Off by default.** A browser does not say how much memory the machine has,
///   so there is no value we could defend for everyone; it is for a device that
///   is short of it (the operator, 2026-11-16).
/// - **The device's, for now — not a rule.** It configures the store the tree is
///   read from, so it must be known before any peer opens; localStorage is this
///   browser profile's. A per-peer limit may be added beside it (the operator,
///   2026-11-16: *"we may add specific limitations for peers too"*).
/// - **Applies at the next reload**: the store takes it when it opens.
///
/// With a bound, a write through the app waits until the disk has taken half
/// of it; one that cannot wait is refused `storage_full`; while the disk is
/// refusing, both are refused — never dropped, never held unbounded.
pub mod unsaved_limit {
    use std::cell::Cell;

    /// localStorage key, in MiB; absent or `0` is off.
    pub const KEY: &str = "entity.store.unsaved_limit_mib";

    /// What Settings offers, in MiB. `0` is off, the default. All under the
    /// wasm instance's 2 GiB ceiling (`build.rs`, `ENTITY_WASM_MAX_MEMORY`),
    /// which the app's own heap shares: a bound at or past it never binds.
    pub const CHOICES_MIB: &[u64] = &[0, 256, 512, 1024];

    thread_local! {
        #[cfg(target_arch = "wasm32")]
        static APPLIED: Cell<Option<u64>> = const { Cell::new(None) };
        /// Native has no localStorage: the choice is kept here, for tests.
        #[cfg(not(target_arch = "wasm32"))]
        static CHOSEN: Cell<u64> = const { Cell::new(0) };
    }

    /// A size in MiB as Settings shows it: whole GiB where it is one.
    pub fn size_label(mib: u64) -> String {
        if mib >= 1024 && mib % 1024 == 0 {
            format!("{} GiB", mib / 1024) // i18n-ignore — byte unit, language-neutral
        } else {
            format!("{mib} MiB") // i18n-ignore — byte unit, language-neutral
        }
    }

    /// The device's choice, in MiB (0: off).
    pub fn chosen_mib() -> u64 {
        #[cfg(target_arch = "wasm32")]
        {
            web_sys::window()
                .and_then(|w| w.local_storage().ok().flatten())
                .and_then(|s| s.get_item(KEY).ok().flatten())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0)
        }
        #[cfg(not(target_arch = "wasm32"))]
        CHOSEN.with(Cell::get)
    }

    /// Record the device's choice. Off removes the key.
    pub fn choose_mib(mib: u64) {
        #[cfg(target_arch = "wasm32")]
        if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = if mib == 0 {
                storage.remove_item(KEY)
            } else {
                storage.set_item(KEY, &mib.to_string())
            };
        }
        #[cfg(not(target_arch = "wasm32"))]
        CHOSEN.with(|c| c.set(mib));
    }

    /// What the store was opened with this load, in MiB (0: off). `None` before
    /// the store is configured, and on native, where there is no such store.
    pub fn in_force_mib() -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            APPLIED.with(Cell::get)
        }
        #[cfg(not(target_arch = "wasm32"))]
        None
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn applied(mib: u64) {
        APPLIED.with(|a| a.set(Some(mib)));
    }
}
