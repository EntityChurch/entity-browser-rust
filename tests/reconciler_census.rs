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
//! and `shell/dom/`, or under `files-host/src/` or `exchange-host/src/`, with a `WindowWatch` field or the folder port's
//! `Box<dyn …port::Watch>` (`DESIGN-2026-11-27-j` §6.1: `KeptSync` moved and holds the port's watch, and
//! a scan of `src/` for `WindowWatch` alone went blind to it), in shipped code. Each must have a row below that names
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
        "files-host/src/share/reconcile.rs",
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
        "KeptSync",
        "files-host/src/folder_sync.rs",
        &["members_prefix"],
        "pulls each folder from each member this peer's person chose (B-122, DESIGN-27-s); `members_prefix` wraps app_paths' `folder_members_prefix`",
    ),
    (
        "ConnectorRegistry",
        "src/adapters/connectivity/connectors.rs",
        &["connectors_prefix", "connector_selection_path"],
        "rewrites the pre-peer boot mirror from the durable selection (B-192: by dispatch)",
    ),
    (
        "Declarations",
        "exchange-host/src/declarations.rs",
        &["feed_follows_prefix", "folder_members_prefix", "conversation_keeps_prefix"],
        "the kept set's DeclarationChanged trigger (B-323); the set itself is `kept_set`, read from the tree per call. A conversation is its keep, not our share (B-333)",
    ),
    ("UserThemes", "src/shell/user_themes.rs", &["themes_prefix"], "reconciles the runtime theme registry"),
    ("PendingDevices", "src/adapters/desktop/device_authorizations.rs", &["backend_auth_prefix"], "asks whether a device is waiting (B-107)"),
    ("BackendSilence", "src/adapters/desktop/backend_silence.rs", &["peer_status_prefix"], "asks whether B has stopped answering (B-223)"),
];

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

/// Every shipped `struct` holding a `WindowWatch` (or the port's `Watch`) field outside a window, by file.
fn derived_population() -> BTreeMap<String, String> {
    let mut files = Vec::new();
    rust_files(Path::new("src"), &mut files);
    rust_files(Path::new("files-host/src"), &mut files);
    rust_files(Path::new("exchange-host/src"), &mut files);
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
                let watch_field = t.contains("WindowWatch,") || t.contains("port::Watch>,");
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
