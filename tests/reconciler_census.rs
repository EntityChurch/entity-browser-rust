//! ⭐ **The reconciler census** (`PLAN-2026-11-20-a` §5c, row 2: *"reconcilers derive their population
//! from the tree at boot, never from a field that starts empty. Census: every reconciler names the tree
//! prefix it rebuilds from"*).
//!
//! A **reconciler** here is an app-lifetime type that holds a `WindowWatch` outside a window: it watches
//! some tree prefixes and, when they change, does work (re-authors policy, syncs a folder, rewrites a
//! boot mirror). Its population — what it acts on — must come from the tree it watches, read at boot
//! (a `WindowWatch` starts dirty, so the first tick is the boot pass), and never from memory that
//! starts empty: `ShareSync.authored` was such a field, and a reload forgot every grant it had made
//! (`B-164`).
//!
//! **The population is derived, not listed** (AP77): every `struct` under `src/` outside `shell/views/`
//! and `shell/dom/`, or under the application SDK (`bindings/sdk-conventions/`), with a `WindowWatch` field or the folder port's
//! `Box<dyn …port::Watch>` (`DESIGN-2026-11-27-j` §6.1: `KeptSync` moved and held the port's watch, and
//! a scan of `src/` for `WindowWatch` alone went blind to it; it retired into `KeptCurrent` with `B-358`), in shipped code. Each must have a row below that names
//! the `app_paths` prefix function(s) it rebuilds from, and each named function must appear in that
//! file's shipped code. A new reconciler with no row fails here; a row whose reconciler is gone fails
//! here.
//!
//! **What this does not check, stated:** that the pass reads by dispatch (a cold body is awaited) —
//! that is the D27 amendment's, and `ConnectorRegistry` broke it until `B-192`. Nor does it see a
//! reconciler that polls without a watch (`PeerRegistry`, which has no watch: it projects the live peer
//! set, not the tree).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `(struct, file, the app_paths prefix functions its pass rebuilds from, what it does)`.
const RECONCILERS: &[(&str, &str, &[&str], &str)] = &[
    (
        "ShareSync",
        // S4.2: the scheduler moved behind the port, so B runs it too; the app's
        // `ShareSync` is a wrapper holding this one, not a second watch.
        "../entity-core-rust/bindings/sdk-conventions/files/src/share/reconcile.rs",
        &["shares_prefix", "share_policy_ledger_prefix"],
        "re-authors the share policy and finishes a withdrawal (B-164)",
    ),
    ("TakeBack", "src/domain/files/kept_files.rs", &["offers_prefix"], "takes back an app file an earlier build offered"),
    (
        "MoveOut",
        "src/domain/files/kept_files.rs",
        &["app_files_prefix"],
        "moves what is left in Kept by apps into My files › App output (B-244)",
    ),
    (
        "ConnectorRegistry",
        "src/adapters/connectivity/connectors.rs",
        &["connectors_prefix", "connector_selection_path"],
        "rewrites the pre-peer boot mirror from the durable selection (B-192: by dispatch)",
    ),
    (
        "Declarations",
        SDK_KEEP,
        // ⭐ Its prefixes are its KINDS' (`DESIGN-2026-12-08-j`): each `KeptKind` names its own, and
        // `every_kept_kind_names_the_records_that_declare_it` below holds each one to them.
        &[],
        "the kept set's DeclarationChanged trigger (B-323), over every kind's `declaration_prefixes`; the set itself is `kept_set`, read from the tree per call",
    ),
    (
        "KeptCurrent",
        SDK_KEEP,
        // `B-342` (1): its watch is on the kernel's liveness records, and which kept links are open is
        // read from them at every look; the first look only records (the start-up pass runs anyway).
        // `B-358`: and on who subscribes to this peer's tree, `KeptSync`'s trigger before it retired (a kept
        // folder is a kind since, `entity_sdk_files::kept::FolderKind`, its prefix held by the kinds row below).
        &["liveness_prefix", "subscribers_prefix"],
        "the kept set's ConnectionEvent trigger (B-342): a kept peer's link opening, or a peer subscribing to ours (B-152, B-358), runs a pass over the open kept peers' subjects",
    ),
    ("UserThemes", "src/shell/user_themes.rs", &["themes_prefix"], "reconciles the runtime theme registry"),
    ("PendingDevices", "src/adapters/desktop/device_authorizations.rs", &["backend_auth_prefix"], "asks whether a device is waiting (B-107)"),
    ("LobbyRoomDefault", "src/shell/app/lobby_room.rs", &["connections_prefix"], "joins the lobby room, grants it to the connections and follows each, whenever they change (B-415)"),
    ("BackendSilence", "src/adapters/desktop/backend_silence.rs", &["peer_status_prefix"], "asks whether B has stopped answering (B-223)"),
    ("PeerNetwork", "src/shell/app/peer_network.rs", &["peer_status_prefix"], "asks each connected peer what it serves when its link opens, for the Peer Network (REFERENCE-CONNECTIONS-UI §3b)"),
    (
        "Notices",
        "src/shell/app/notices.rs",
        // The producers each subscribe their own population through the notifier's watch (`Producer::start`,
        // `notices/{chat,connections}.rs`): chat from the conversation keeps, against its mark in the tree;
        // connections from the kernel's liveness records, whose first look only records.
        &["notices_prefix"],
        "runs every notification producer (a chat message to me, a peer connected or disconnected) over the subscription it holds from boot; redraws the drop-down (B-392)",
    ),
];

/// `entity_sdk::keep`, in core-rust's tree beside ours: the keep loop, lifted into the SDK (`B-345`).
const SDK_KEEP: &str = "../entity-core-rust/bindings/sdk/src/keep.rs";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read src") {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Shipped code only: up to the file's first `#[cfg(test)]` MODULE. Not its first `#[cfg(test)]`:
/// `folder_sync.rs` and `connectors.rs` gate test-only items above their reconcilers, and cutting
/// there hid both (measured, the census's first run).
fn shipped(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    let mut out = String::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim() == "#[cfg(test)]" {
            if let Some(next) = lines.peek() {
                let n = next.trim_start();
                if n.starts_with("mod ") || n.starts_with("pub mod ") || n.starts_with("pub(crate) mod ") {
                    break;
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The workspace's library members, read from `Cargo.toml` (`tools/members.py` is the same rule):
/// a new member is in the census the day it is added, with no list to remember (AP77).
///
/// ⭐ **And every crate of the application SDK** (`B-345`): ours in core-rust's `bindings/sdk-conventions/`, listed
/// from the directory (`tools/members.py` `owned`). An empty listing is a red: a census over nothing
/// reports clean.
fn library_members() -> Vec<String> {
    let manifest = std::fs::read_to_string("Cargo.toml").expect("Cargo.toml");
    let line = manifest.lines().find(|l| l.trim_start().starts_with("members")).expect("a `members` line");
    let mut dirs: Vec<String> =
        line.split('"').skip(1).step_by(2).filter(|m| *m != "worker").map(str::to_string).collect();
    let mut sdk: Vec<String> = std::fs::read_dir(SDK_APP)
        .unwrap_or_else(|e| panic!("{SDK_APP}: {e} — the application SDK moved; re-point SDK_APP"))
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("Cargo.toml").is_file())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    assert!(!sdk.is_empty(), "{SDK_APP} holds no crate");
    sdk.sort();
    dirs.extend(sdk);
    dirs
}

/// The application SDK's crates, ours in core-rust's tree (`B-345`).
const SDK_APP: &str = "../entity-core-rust/bindings/sdk-conventions";

/// Every shipped `struct` holding a `WindowWatch` (or the port's `Watch`) field outside a window, by file.
fn derived_population() -> BTreeMap<String, String> {
    let mut files = Vec::new();
    rust_files(Path::new("src"), &mut files);
    for member in library_members() {
        rust_files(&Path::new(&member).join("src"), &mut files);
    }
    // ⭐ The keep loop's two reconcilers live in OUR SDK module now (`B-345`): still ours, still run here.
    files.push(PathBuf::from(SDK_KEEP));
    let mut found = BTreeMap::new();
    for path in files {
        let rel = path.to_string_lossy().replace('\\', "/");
        if rel.contains("src/shell/views/") || rel.contains("src/shell/dom/") || rel.ends_with("window_watch.rs") {
            continue;
        }
        let mut current: Option<String> = None;
        for line in shipped(&path).lines() {
            let t = line.trim_start();
            if let Some(rest) = t.strip_prefix("pub struct ").or_else(|| t.strip_prefix("struct ")) {
                current = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().map(str::to_string);
            } else if t.starts_with('}') && !line.starts_with(' ') {
                current = None;
            }
            if let Some(name) = &current {
                // An OWNED watch: a field that borrows one (`&'a mut WindowWatch`, `notices::Scan`, 12-18 (h)) is a
                // reconciler's watch lent for one pass, and the reconciler that owns it has the row.
                let borrowed = t.contains("&'") || t.contains("&mut ");
                let watch_field = !borrowed
                    && (t.contains("WindowWatch,") || t.contains("port::Watch>,") || t.contains("dyn Watch>,"));
                if !t.starts_with("//") && watch_field && t.contains(':') {
                    found.insert(name.clone(), rel.clone());
                }
            }
        }
    }
    // The composition root holds windows, not a watch of its own; it is not a reconciler.
    found.remove("EntityApp");
    found
}

#[test]
fn every_reconciler_names_the_tree_it_rebuilds_from() {
    let derived = derived_population();
    assert!(derived.len() >= 5, "anti-vacuity: the scan found {derived:?}");
    let listed: BTreeMap<String, String> = RECONCILERS.iter().map(|(n, f, _, _)| (n.to_string(), f.to_string())).collect();
    let unlisted: Vec<_> = derived.iter().filter(|(n, _)| !listed.contains_key(*n)).collect();
    assert!(
        unlisted.is_empty(),
        "a reconciler with no census row — name the tree prefix it rebuilds from, and make its first pass the boot pass: {unlisted:?}"
    );
    let gone: Vec<_> = listed.iter().filter(|(n, _)| !derived.contains_key(*n)).collect();
    assert!(gone.is_empty(), "census rows whose reconciler is gone or moved: {gone:?} (derived: {derived:?})");
    for (name, file, prefixes, _) in RECONCILERS {
        assert_eq!(derived.get(*name).map(String::as_str), Some(*file), "{name} moved");
        let code = shipped(Path::new(file));
        for p in *prefixes {
            assert!(code.contains(p), "{name} claims to rebuild from `{p}`, which {file} never names");
        }
    }
}

/// `(kind, file, the app_paths prefix functions its declarations are read from)` — every `KeptKind`
/// (`DESIGN-2026-12-08-j`). The kept set is the union of these, so a kind that reads its population
/// from anywhere but the tree, or names no prefix, is the `B-164` shape one level up.
const KEPT_KINDS: &[(&str, &str, &[&str])] = &[
    ("FeedKind", "../entity-core-rust/bindings/sdk-conventions/feed/src/kept.rs", &["feed_follows_prefix"]),
    ("FolderKind", "../entity-core-rust/bindings/sdk-conventions/files/src/kept.rs", &["folder_members_prefix"]),
    // A conversation is its keep, not our share (B-333).
    ("ConversationKind", "../entity-core-rust/bindings/sdk-conventions/chat/src/kept.rs", &["conversation_keeps_prefix"]),
    // The page's one named extra, until the apps' records are a package's (B-341 step 3).
    ("AppCatalogKind", "src/domain/kept.rs", &["adoptions_prefix"]),
    // ⭐ The first kind on the one keep declaration (K-6, `B-408`): `keeps/repository/`, written only by `app/keep`.
    ("RepositoryKind", "../entity-core-rust/bindings/sdk-conventions/repos/src/kept.rs", &["kind_prefix", "armed"]),
    // A named room followed from one holder (B-415, CHAT §6a.3): `named-room-follows/{id}/{holder}`.
    ("FollowKind", "../entity-core-rust/bindings/sdk-conventions/chat/src/lobby.rs", &["named_room_follows_prefix"]),
    // What each connection calls itself, read from it (B-441): declared by the person's connections.
    ("ProfileKind", "src/adapters/connectivity/self_names.rs", &["connections_prefix"]),
];

/// Every shipped `impl KeptKind<…> for X`, by file.
fn derived_kinds() -> BTreeMap<String, String> {
    let mut files = Vec::new();
    rust_files(Path::new("src"), &mut files);
    for member in library_members() {
        rust_files(&Path::new(&member).join("src"), &mut files);
    }
    let mut found = BTreeMap::new();
    for path in files {
        let rel = path.to_string_lossy().replace('\\', "/");
        for line in shipped(&path).lines() {
            // `impl KeptKind<HostPorts> for X`: the kind slot is the SDK's, generic over the port family
            // (`B-345`), so the header carries it; any spelling of the family still counts.
            let rest = line.trim_start().strip_prefix("impl KeptKind").and_then(|r| r.split_once(" for ")).map(|(_, r)| r);
            if let Some(rest) = rest {
                let name = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
                found.insert(name.to_string(), rel.clone());
            }
        }
    }
    found
}

#[test]
fn every_kept_kind_names_the_records_that_declare_it() {
    let derived = derived_kinds();
    assert!(derived.len() >= 4, "anti-vacuity: the scan found {derived:?}");
    let listed: BTreeMap<String, String> = KEPT_KINDS.iter().map(|(n, f, _)| (n.to_string(), f.to_string())).collect();
    assert_eq!(derived, listed, "a kind with no census row, or a row whose kind is gone or moved");
    for (name, file, prefixes) in KEPT_KINDS {
        let code = shipped(Path::new(file));
        for p in *prefixes {
            assert!(code.contains(p), "{name} claims its declarations are under `{p}`, which {file} never names");
        }
    }
}
