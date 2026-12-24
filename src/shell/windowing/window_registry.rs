//! The standard window-type roster — **one source of truth**.
//!
//! Before this module the 15 `register_type(…::window_type())` calls lived
//! inline in `EntityApp::build_wasm_app`, and nothing else could enumerate the
//! roster. The startup-surface settings control needs that list (to offer
//! "boot into <window type>"), and a second hand-maintained copy would drift
//! (handoff §6.3 — and CLAUDE.md already drifted to "Ten Windows" while 15 are
//! registered). So the roster lives here, built once, consumed by both the
//! registrar ([`standard_window_types`]) and the UI ([`standard_window_type_meta`]).
//!
//! Non-gated: the `…::window_type()` factories compile natively, so the
//! drift-guard test runs in `cargo test` without WASM.

use crate::shell::views::{
    access_log::AccessLogWindow,
    chain_trace::ChainTraceWindow,
    content_stream::ContentStreamWindow,
    entity_tree::EntityTreeWindow,
    event_log::EventLogWindow,
    feed::FeedWindow,
    execute_console::ExecuteConsoleWindow,
    file_transfer::FileTransferWindow,
    games::AppWindow,
    key_manager::KeyManagerWindow,
    knowledge_base::KnowledgeBaseWindow,
    path_tap::PathTapWindow,
    peer_connections::PeerConnectionsWindow,
    peer_management::PeerManagementWindow,
    programs::ProgramsWindow,
    query_console::QueryConsoleWindow,
    registry_browser::RegistryBrowserWindow,
    settings::SettingsWindow,
    shell::ShellWindow,
    site_editor::SiteEditorWindow,
    storage::StorageWindow,
    system_overview::SystemOverviewWindow,
    notifications::NotificationsWindow,
    theme_editor::ThemeEditorWindow,
    wire_recorder::WireRecorderWindow,
};
use crate::shell::windowing::window::{WindowCategory, WindowScope, WindowType};

/// The standard window types, in registration order. The single source —
/// `build_wasm_app` registers exactly these, and the settings UI reads their
/// metadata from the same list. Add a window here and it shows up in both.
/// (Was 22 until the standalone "System Overview" window was merged into the
/// System window — one System window, S2. Its type key is now "System Overview";
/// the legacy "System Backend" key still resolves via `canonical_window_type`.
/// 25 → 24 when Games and Apps merged into one "Apps" launcher with category
/// filters; "Games" is likewise a legacy key resolved by the same function.)
pub fn standard_window_types() -> Vec<WindowType> {
    vec![
        EntityTreeWindow::window_type(),
        AppWindow::apps_window_type(),
        KnowledgeBaseWindow::window_type(),
        ProgramsWindow::window_type(),
        KeyManagerWindow::window_type(),
        PeerConnectionsWindow::window_type(),
        crate::shell::views::files::FilesWindow::window_type(),
        FileTransferWindow::window_type(),
        crate::shell::views::sharing::SharingWindow::window_type(),
        ExecuteConsoleWindow::window_type(),
        QueryConsoleWindow::window_type(),
        RegistryBrowserWindow::window_type(),
        SettingsWindow::window_type(),
        crate::shell::views::keybinds::KeybindsWindow::window_type(),
        EventLogWindow::window_type(),
        FeedWindow::window_type(),
        PeerManagementWindow::window_type(),
        ShellWindow::window_type(),
        crate::shell::views::chat::ChatWindow::window_type(),
        ChainTraceWindow::window_type(),
        PathTapWindow::window_type(),
        WireRecorderWindow::window_type(),
        ContentStreamWindow::window_type(),
        crate::shell::views::content_site::ContentSiteWindow::window_type(),
        StorageWindow::window_type(),
        SiteEditorWindow::window_type(),
        SystemOverviewWindow::window_type(),
        crate::shell::views::system_monitor::SystemMonitorWindow::window_type(),
        AccessLogWindow::window_type(),
        NotificationsWindow::window_type(),
        ThemeEditorWindow::window_type(),
        crate::shell::views::terminal::TerminalWindow::window_type(),
        crate::shell::views::repos::ReposWindow::window_type(),
        crate::shell::views::builds::BuildsWindow::window_type(),
        crate::shell::views::guide::GuideWindow::window_type(),
    ]
}

/// Lightweight `(name, scope)` view of the roster for UI consumers that only
/// need to label + scope-filter the list (no factory fn pointer). Same source
/// as [`standard_window_types`], so it can't drift.
pub fn standard_window_type_meta() -> Vec<(&'static str, WindowScope)> {
    standard_window_types()
        .iter()
        .map(|t| (t.name, t.scope))
        .collect()
}

/// The user-facing menu grouping: each category and the window names under it,
/// in display order. **This is the one place to re-sort the menu** — move a name
/// between groups, reorder within a group, and both the palette and the
/// drift-guard test follow.
///
/// Membership is by `name` (the `&'static str` from each `window_type()`), which
/// keeps the mapping a flat, readable table without threading a category field
/// through all 19 factories. The drift test below proves every registered window
/// appears here exactly once.
pub fn window_groups() -> Vec<(WindowCategory, Vec<&'static str>)> {
    use WindowCategory::*;
    vec![
        (
            AppsContent,
            // "Programs" is the identity key; the label reads "Entity Native
            // Apps". It is a WINDOW beside Apps, not a group of its own — it
            // briefly had its own heading and that overstated it: one row under
            // its own banner reads as a whole area of the product, when what it
            // is is a second launcher. Keeping it here, directly after Apps,
            // says "another thing you can run" without the promotion.
            // "Feed" sits between Chat and Site Browser because that is what it
            // is between: Chat is people you are talking to, Site Browser is
            // things you went looking for, and a feed is somebody you decided to
            // keep reading. It is `WindowScope::Peer` — a follow list is a
            // property of the peer whose tree holds it.
            vec![
                "Apps",
                "Programs",
                "Chat",
                "Feed",
                "Site Browser",
                "Site Creator",
                // ⭐ A repository is a kind beside sites and the feed (operator 12-13 (c), `B-374`):
                // any peer's, read live, mostly a reader.
                "Repositories",
                // ⭐ What a host built from them, every run with its settings (`B-381`).
                "Builds",
                // Knowledge Base left the menu 2026-12-02 (`B-256`); still
                // registered — see the tests' `RETIRED_WINDOW_TYPES`.
            ],
        ),
        (
            System,
            // ⭐ **One window per question a person asks** (`DESIGN-2026-12-13-k`
            // §4): is the native peer running and what does it offer (System
            // Overview, titled *Native peer*) · which peers do I know (Connections)
            // · who holds what (Sharing) · my files and theirs · my settings.
            // Fifteen windows sat here until 12-13 and the operator called the
            // result *"out of control"*; the rest are under Advanced.
            vec![
                // ⭐ The User Guide (`B-391`): its own button on the top bar is the way in; listed here too, so the
                // menu holds every window a person can open.
                "User Guide", // i18n-ignore — identity key
                "System Overview",
                // ⭐ A shell on the native peer (`B-375`), beside the window that turns it on.
                "Terminal",
                "Peer Connections",
                // ⭐ **Sharing beside Connections**: *who holds what* is asked
                // about the peers the list above shows. It is
                // `WindowScope::Peer` — a share is published by the peer whose
                // tree holds it.
                "Sharing",
                // Files beside File Transfer: my files, then peers' files
                // (DESIGN-2026-09-14-b — one home per file operation).
                "Files",
                "File Transfer",
                "Settings",
            ],
        ),
        (
            Advanced,
            vec![
                "System Monitor",
                "Storage",
                "Access Log",
                "Key Manager",
                // **Moved out of Apps & Content, 2026-08-21, operator's call**,
                // then out of System with the rest of this group (12-13 (k)):
                // "Registry Browser" is protocol vocabulary, plumbing until
                // naming has a surface a non-implementer would go looking for.
                "Registry Browser",
                // The peer list (create, start, stop, delete local peers), and
                // since 12-13 (k) the only home of the system peers' identities.
                "Peers",
                "Keybinds",
                "Notifications",
                "Theme Editor",
            ],
        ),
        (
            Developer,
            vec![
                "Entity Tree",
                "Shell",
                "Execute Console",
                "Query Console",
                "Event Log",
                "Chain Trace",
                "Path Tap",
                "Wire Recorder",
                "Content Stream",
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Windows still registered but no longer offered in the menu (`B-256`). A
    /// desk that saved one still restores it and the Shell's `open` still spawns
    /// it; nobody is shown it as something to choose.
    ///
    /// ⭐ Knowledge Base, 2026-12-02, the operator: *"we should probably just
    /// deprecate knowledge base as an option"*.
    const RETIRED_WINDOW_TYPES: &[&str] = &[
        "Knowledge Base", // i18n-ignore — identity key; mirrors WindowType.name
    ];

    #[test]
    fn meta_matches_registered_types_no_drift() {
        let full = standard_window_types();
        let meta = standard_window_type_meta();
        assert_eq!(full.len(), meta.len());
        for (t, (name, scope)) in full.iter().zip(meta.iter()) {
            assert_eq!(t.name, *name);
            assert_eq!(t.scope, *scope);
        }
    }

    /// The roster count is deliberately hard-coded: a window silently appearing
    /// or vanishing is exactly the drift this file exists to catch, so the
    /// number moves only in a commit that meant to move it. (Name kept honest —
    /// it has said "twentytwo" through three counts; the assertion is the fact.)
    #[test]
    fn roster_is_twentyfive_and_settings_is_system_scoped() {
        let meta = standard_window_type_meta();
        // 25 → 24: Games and Apps merged into one launcher with category chips.
        // 24 → 25: the Registry Browser — the naming chain's product surface,
        // where before it was reachable only from the Shell's `name` verb.
        // 25 → 26: Feed — the first product surface over APP-CONVENTION-FEED,
        // and the first consumer of `feed_read` / `feed_fetch` / `feed_follows`.
        // 26 → 27: Files — one home for this device's own files
        // (DESIGN-2026-09-14-b).
        // 27 → 28: System Monitor (DESIGN-2026-09-14-c).
        // 28 → 29: Sharing — *who can see this, and how do I take it back*.
        // Before it, nothing in the product read the shares prefix, so every
        // standing cross-peer grant this host authored was invisible to the
        // person who authorized it (`B-9`'s rule, met from the other side).
        // 29 → 30: Keybinds — the keyboard panel out of Settings into a
        // window of its own (the operator, 12-03 (f)).
        // 30 → 31: Terminal — a shell on a native peer over `host/process` (`B-375`).
        // 31 → 32: Repositories — any peer's repositories, read live (`B-374`).
        // 32 → 33: Builds — what a host built and ran, every run with its settings (`B-381`).
        // 33 → 34: User Guide — topics, the glossary and search (`B-391`, toolset model §5).
        // 34 → 35: Notifications (`make new-window`).
        assert_eq!(meta.len(), 35, "the standard roster is 35 windows");
        // **System-scoped, and it was already so while it sat in the Apps &
        // Content menu.** A registry pin is deployment infrastructure read from
        // the durable `SessionConfig`, not a property of whichever peer a window
        // is bound to — the same split the `connector` verb got wrong once by
        // using the bound peer and quietly managing a second registry. The menu
        // move (2026-08-21) touched the group and not this, which is the point
        // worth keeping: **scope and category are orthogonal**, so re-categorising
        // a window must never be allowed to drag its scope along. This assert is
        // what would catch that.
        let registry =
            meta.iter().find(|(n, _)| *n == "Registry Browser").expect("Registry Browser present");
        assert_eq!(registry.1, WindowScope::System);
        assert_eq!(
            meta.iter().filter(|(n, _)| *n == "Games").count(),
            0,
            "Games is retired — it resolves to Apps via canonical_window_type"
        );
        // Spot-check the scope partition the settings filter relies on.
        let settings = meta.iter().find(|(n, _)| *n == "Settings").expect("Settings present");
        assert_eq!(settings.1, WindowScope::System);
        let tree = meta.iter().find(|(n, _)| *n == "Entity Tree").expect("Entity Tree present");
        assert_eq!(tree.1, WindowScope::Peer);
        // The Site Creator (formerly "Site Editor") is Peer-scoped (it edits sites on a chosen peer).
        let editor = meta.iter().find(|(n, _)| *n == "Site Creator").expect("Site Creator present");
        assert_eq!(editor.1, WindowScope::Peer);
    }

    /// Every registered window must appear in exactly one menu group, and no
    /// group may name a window that isn't registered. This catches the common
    /// mistake: add a window to `standard_window_types` but forget to file it
    /// under a category, leaving it invisible in the palette.
    #[test]
    fn every_window_is_in_exactly_one_group() {
        let registered: HashSet<&'static str> =
            standard_window_types().iter().map(|t| t.name).collect();

        let mut grouped: Vec<&'static str> = Vec::new();
        for (_cat, names) in window_groups() {
            grouped.extend(names);
        }
        let grouped_set: HashSet<&'static str> = grouped.iter().copied().collect();

        assert_eq!(
            grouped.len(),
            grouped_set.len(),
            "a window is listed under more than one group"
        );
        let retired: HashSet<&'static str> = RETIRED_WINDOW_TYPES.iter().copied().collect();
        assert!(
            grouped_set.is_disjoint(&retired),
            "a retired window is still offered in the menu"
        );
        assert_eq!(
            grouped_set.union(&retired).copied().collect::<HashSet<_>>(),
            registered,
            "menu groups + retired must cover exactly the registered roster (missing or stale name)"
        );
    }

    /// `B-389` item 4 (toolset model §8, Stage 0): every registered window type has
    /// a one-line description — the text a tooltip, the Guide's reference and an
    /// agent's command description share. A new window with no line is red here,
    /// and so is a line left behind for a window that is gone (it would be the
    /// description of nothing).
    #[test]
    fn every_window_type_has_a_description_and_no_line_is_orphaned() {
        let missing: Vec<&str> = standard_window_types()
            .iter()
            .map(|t| t.name)
            .filter(|n| crate::i18n::window_description(n).is_none())
            .collect();
        assert!(missing.is_empty(), "window types with no `window_about.*` line: {missing:?}");

        let slugs: HashSet<String> = standard_window_types()
            .iter()
            .map(|t| crate::i18n::window_slug_for_test(t.name))
            .collect();
        let orphans: Vec<&str> = crate::i18n::en_keys_with_prefix("window_about.")
            .into_iter()
            .filter(|k| !slugs.contains(&k["window_about.".len()..]))
            .collect();
        assert!(orphans.is_empty(), "`window_about.*` lines for no registered window: {orphans:?}");
    }
}
