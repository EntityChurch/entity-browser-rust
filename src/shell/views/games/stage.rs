//! The player stage's two size affordances, as rules rather than as DOM.
//!
//! A running app has **three** ways to get bigger, and until now two of them
//! looked like the same control:
//!
//! 1. **Maximize** (`▢`, the window header) — the *window* covers the viewport.
//!    Not ours; it belongs to every window and lives in `dom::mod`.
//! 2. **Expand** (`⤢`, the player bar) — the *stage* stops being a capped,
//!    centered box and fills whatever window it is in.
//! 3. **Full screen** (`⛶`, the player bar) — the player leaves the page
//!    entirely and fills the physical screen.
//!
//! The first two together still leave two bars of chrome above the app (the
//! window header and the player bar) plus the browser's own, which on a laptop
//! is most of the reason a game feels cramped. (3) is what removes them.
//!
//! **Full screen implies expanded, and that is not a convenience.** A stage
//! still capped at its 680px square, centered on a 27-inch screen, reads as a
//! broken transition rather than as a deliberate size — so entering forces the
//! stage full-bleed. The window-level expand state is *remembered* and restored
//! on the way out, because the trip through full screen is not a decision about
//! how the app should look inside its window.
//!
//! While full screen, **Expand is not offered at all**. It can only be "on", so
//! rendering it is chrome claiming to be a control — the same rule that keeps a
//! single surviving category chip off the launcher.
//!
//! Kept here, native-side, because these are the parts that can be *wrong*:
//! which label a button carries and whether it is offered. Whether the engine
//! actually grants the request is a DOM fact no native test can see, and the
//! caller observes it via `fullscreenchange` rather than by assuming its own
//! click worked.

/// The player bar's size controls for one state of the world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageChrome {
    /// Is the stage full-bleed — filling its container rather than capped and
    /// centered? (The `gm-expanded` class.)
    pub expanded: bool,
    /// Render the Expand/Collapse button at all?
    pub expand_offered: bool,
    /// i18n key for the Expand/Collapse label. Meaningless when
    /// `expand_offered` is false.
    pub expand_label_key: &'static str,
    /// i18n key for the Expand/Collapse `title`.
    pub expand_title_key: &'static str,
    /// i18n key for the full-screen button's label.
    pub full_label_key: &'static str,
    /// i18n key for the full-screen button's `title`.
    pub full_title_key: &'static str,
}

/// Resolve the player bar's controls.
///
/// `fullscreen` is what the engine reports **now** (via `:fullscreen`), never
/// what we asked for — a refused request and an Esc both have to land here.
/// `expanded_in_window` is the state the stage should return to once full
/// screen ends; it is the user's standing answer for the windowed case.
pub fn stage_chrome(fullscreen: bool, expanded_in_window: bool) -> StageChrome {
    let expanded = fullscreen || expanded_in_window;
    StageChrome {
        expanded,
        expand_offered: !fullscreen,
        expand_label_key: if expanded_in_window { "btn.collapse" } else { "btn.expand" },
        expand_title_key: if expanded_in_window {
            "tooltip.restore_size"
        } else {
            "tooltip.fill_window"
        },
        full_label_key: if fullscreen { "btn.exit_full_screen" } else { "btn.full_screen" },
        full_title_key: if fullscreen {
            "tooltip.leave_full_screen"
        } else {
            "tooltip.fill_screen"
        },
    }
}

/// **Which launcher this is** — the one fact every affordance around the grid
/// derives from.
///
/// ⛔⛔ **This exists because three parallel booleans got miswired on the first
/// try, and a browser found it.** `GridView` carried `saves_entry` and
/// `detail_entry`, `controls_row` took a third called `sources_entry`, and the
/// call site handed it `detail_entry` — so *Where these come from* appeared
/// **inside somebody else's catalog**, which is the one place the surface's own
/// doc says it must not. Every gate was green: nothing native could see it, and
/// the rule lived in a comment.
///
/// ⇒ one input, one derivation, and the only way to be wrong is to be wrong
/// about which launcher you are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherKind {
    /// The Apps window on the person's own list.
    OwnList,
    /// The Apps window showing a publisher's catalog
    /// ([`crate::domain::apps::sources::AppScope::Publisher`]).
    Browsing,
    /// The Apps window showing every publisher the registry walk found
    /// ([`crate::domain::apps::sources::AppScope::Registry`]). A browse, wider.
    Registry,
    /// The Entity Native launcher — built-in programs, this build's own.
    BuiltIn,
}

/// What a launcher grid offers around its cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LauncherChrome {
    /// The way into the Saves panel. ⛔ Never while browsing (the panel is the
    /// person's own state) and never for built-in programs (they save nothing).
    pub saves: bool,
    /// The way into *where your apps come from*. ⛔ Never while browsing: the
    /// question has one answer there and the heading already gave it.
    pub sources: bool,
    /// A *Details* control beside each card. ⭐ Offered while browsing too —
    /// *what is this and who published it* is exactly the question somebody
    /// looking at a stranger's catalog has, and answering it takes nothing.
    pub details: bool,
    /// The way back to the person's own list. Only when we are not on it.
    pub back_to_own: bool,
    /// The scope tabs, *My apps* · *Search the registry* (`B-257` U3): on the
    /// person's own list and in the registry scope, never inside one
    /// publisher's catalog — and drawn only where a registry is pinned, which
    /// the grid is told.
    pub registry: bool,
}

/// Resolve what a launcher grid offers.
pub fn launcher_chrome(kind: LauncherKind) -> LauncherChrome {
    match kind {
        LauncherKind::OwnList => {
            LauncherChrome { saves: true, sources: true, details: true, back_to_own: false, registry: true }
        }
        LauncherKind::Browsing => {
            LauncherChrome { saves: false, sources: false, details: true, back_to_own: true, registry: false }
        }
        // The registry scope is the second tab, so the tabs are its way back
        // (`B-257` U3): no ← button over them.
        LauncherKind::Registry => {
            LauncherChrome { saves: false, sources: false, details: true, back_to_own: false, registry: true }
        }
        // A built-in program has no publisher, no origin, no route and no
        // release — every row of a detail view would read *not declared*,
        // which is a worse answer than not asking.
        LauncherKind::BuiltIn => {
            LauncherChrome { saves: false, sources: false, details: false, back_to_own: false, registry: false }
        }
    }
}

/// What the registry scope says about its walk (`B-257` chunk 3), worded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkLine {
    pub lines: Vec<String>,
    /// Names are left to read and no pass is running: offer the next chunk.
    pub more: bool,
}

/// ⭐ **The registry scope's lines, from the walk's [`Status`] alone** — so
/// what it counts is what the grid's publishers come from (AP83). `None` is
/// *nothing listed yet* (no pin, or the first pass has not landed).
///
/// [`Status`]: crate::domain::apps::registry_walk::Status
pub fn walk_line(status: Option<&crate::domain::apps::registry_walk::Status>, reading: bool) -> WalkLine {
    let mut lines = vec![crate::i18n::t("apps.registry_note", &[])];
    let mut more = false;
    if let Some(st) = status {
        lines.push(crate::i18n::t(
            "apps.walk_read",
            &[
                ("read", &st.read.to_string()),
                ("names", &st.names.to_string()),
                ("publishers", &st.publishers_with_apps.to_string()),
            ],
        ));
        if st.not_read() > 0 {
            lines.push(crate::i18n::t("apps.walk_unread", &[("count", &st.not_read().to_string())]));
            more = true;
        }
        if !st.listing_complete {
            lines.push(crate::i18n::t("apps.walk_partial", &[]));
        }
    }
    if reading {
        lines.push(crate::i18n::t("apps.walk_reading", &[]));
    }
    WalkLine { lines, more: more && !reading }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// *Read more* is offered exactly when names are unread and no pass runs —
    /// never a button that would start a second walk over the first.
    #[test]
    fn read_more_is_offered_only_with_names_left_and_no_pass_running() {
        use crate::domain::apps::registry_walk::Status;
        let left = Status { names: 12, read: 8, publishers_with_apps: 3, listing_complete: true };
        let done = Status { read: 12, ..left.clone() };
        assert!(walk_line(Some(&left), false).more);
        assert!(!walk_line(Some(&left), true).more, "a pass is running");
        assert!(!walk_line(Some(&done), false).more, "nothing left");
        assert!(!walk_line(None, false).more, "nothing listed yet");
        let partial = Status { listing_complete: false, ..done };
        assert_eq!(walk_line(Some(&partial), false).lines.len(), 3, "the cut-short line is said");
        assert_eq!(walk_line(Some(&left), true).lines.len(), 4, "note, counts, unread, reading");
    }

    /// ⛔⛔ **The defect this enum was written for**: the accounting view was
    /// reachable from inside a publisher's catalog, because the flag that
    /// decided it was the one that means *cards have a Details button*.
    #[test]
    fn where_these_come_from_is_never_offered_inside_somebody_elses_catalog() {
        assert!(!launcher_chrome(LauncherKind::Browsing).sources);
        assert!(!launcher_chrome(LauncherKind::Browsing).saves);
        assert!(launcher_chrome(LauncherKind::OwnList).sources);
        assert!(launcher_chrome(LauncherKind::OwnList).saves);
    }

    /// ⭐ …and *Details* is the one affordance that **does** survive a browse.
    #[test]
    fn details_survives_a_browse_and_a_built_in_launcher_offers_none_of_it() {
        assert!(launcher_chrome(LauncherKind::Browsing).details);
        let builtin = launcher_chrome(LauncherKind::BuiltIn);
        assert_eq!(
            builtin,
            LauncherChrome { saves: false, sources: false, details: false, back_to_own: false, registry: false }
        );
    }

    /// The registry scope is the second tab (`B-257` U3): the tabs are drawn on
    /// the person's own list and in the registry scope, the tabs are its way
    /// back (no ← over them), and the person's own panels are not in it. Inside
    /// one publisher's catalog there are no tabs, and the ← is the way back.
    #[test]
    fn the_registry_scope_is_the_second_tab_and_a_publishers_catalog_has_none() {
        let registry = launcher_chrome(LauncherKind::Registry);
        assert!(registry.registry && !registry.back_to_own && !registry.saves && !registry.sources && registry.details);
        assert!(launcher_chrome(LauncherKind::OwnList).registry);
        assert!(!launcher_chrome(LauncherKind::Browsing).registry);
        assert!(!launcher_chrome(LauncherKind::BuiltIn).registry);
    }

    #[test]
    fn the_way_back_exists_only_off_the_persons_own_list() {
        assert!(launcher_chrome(LauncherKind::Browsing).back_to_own);
        assert!(!launcher_chrome(LauncherKind::OwnList).back_to_own);
        assert!(!launcher_chrome(LauncherKind::BuiltIn).back_to_own);
    }

    #[test]
    fn full_screen_forces_the_stage_full_bleed_whatever_the_window_state_was() {
        // The reason this is a rule and not a nicety: a 680px-capped stage
        // centered on a full screen looks like the transition failed.
        assert!(stage_chrome(true, false).expanded);
        assert!(stage_chrome(true, true).expanded);
    }

    #[test]
    fn leaving_full_screen_returns_to_the_window_size_the_user_chose() {
        // The trip through full screen must not silently re-answer "how big
        // should this be inside its window".
        assert!(!stage_chrome(false, false).expanded, "a collapsed stage stays collapsed");
        assert!(stage_chrome(false, true).expanded, "an expanded stage stays expanded");
    }

    #[test]
    fn expand_is_not_offered_while_full_screen() {
        // It could only ever be "on" there — a button with one reachable state
        // is chrome pretending to be a control.
        assert!(!stage_chrome(true, false).expand_offered);
        assert!(!stage_chrome(true, true).expand_offered);
        assert!(stage_chrome(false, false).expand_offered);
        assert!(stage_chrome(false, true).expand_offered);
    }

    #[test]
    fn the_expand_label_tracks_the_window_state_not_the_screen_state() {
        // While full screen the stage IS expanded, but the button (when it
        // returns) must offer the way back to what the window looked like —
        // otherwise exiting full screen leaves a button labelled "Collapse"
        // over a stage that is not expanded.
        assert_eq!(stage_chrome(true, false).expand_label_key, "btn.expand");
        assert_eq!(stage_chrome(true, true).expand_label_key, "btn.collapse");
    }

    #[test]
    fn the_full_screen_button_names_the_way_out_once_we_are_in() {
        let out = stage_chrome(true, false);
        assert_eq!(out.full_label_key, "btn.exit_full_screen");
        assert_eq!(out.full_title_key, "tooltip.leave_full_screen");
        let inn = stage_chrome(false, false);
        assert_eq!(inn.full_label_key, "btn.full_screen");
        assert_eq!(inn.full_title_key, "tooltip.fill_screen");
    }

    #[test]
    fn every_key_this_module_names_exists_in_the_en_catalog() {
        // A label key with no catalog entry renders as the raw key — visible,
        // ugly, and exactly the kind of thing that ships because the surface it
        // is on is behind a click. Property over the whole reachable set, not a
        // spot check of the two states someone happened to look at.
        let keys: Vec<&'static str> = [(true, true), (true, false), (false, true), (false, false)]
            .iter()
            .flat_map(|&(fs, ex)| {
                let c = stage_chrome(fs, ex);
                [c.expand_label_key, c.expand_title_key, c.full_label_key, c.full_title_key]
            })
            .collect();
        for key in keys {
            assert!(
                crate::i18n::EN.iter().any(|(k, _)| *k == key),
                "stage chrome names `{key}`, which the EN catalog does not carry"
            );
        }
    }
}
