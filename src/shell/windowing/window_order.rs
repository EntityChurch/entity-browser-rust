//! `window_order` — **where a new window appears, and the one sequence every
//! surface that lists windows reads.**
//!
//! **This module is pure.** No DOM, no peer, no tree: a preference, and one
//! function that applies it to a list of ids.
//!
//! ## ⭐⭐ Why this exists: five surfaces disagreed, and nothing said so
//!
//! Until 2026-10-29 this shell had **two** orderings live at once and no way to
//! tell which one you were looking at:
//!
//! | surface | order it used |
//! |---|---|
//! | the scrolling column | **newest first** (`dom`'s sections are *prepended*) |
//! | the scrolling row | **newest first** (the same prepend) |
//! | the taskbar's buttons | spawn order (`WindowManager::windows`) |
//! | the palette's *Open Windows* list | spawn order |
//! | a tile in an arrangement, and the automatic fill | spawn order |
//!
//! Both answers are defensible. What is not defensible is *both*: the second
//! taskbar button and the second tile were the same window, and the second card
//! down the column was a third one — so switching between a scrolling layout and
//! a slot layout silently re-sequenced everything. That was
//! `REFERENCE-WINDOW-PLACEMENT.md`'s **G2** and the most likely source of the
//! operator's report:
//!
//! > *"I've been having windows move spots on me a little bit."*
//!
//! > *"We have the open windows stack, which shows it … but the location and
//! > the view is actually not matching. Because right now our setting is to put
//! > new windows at the top of the stack. So maybe we want to align those two."*
//!
//! ⇒ **One preference, read by every surface.** The disagreement is gone by
//! construction rather than by five call sites being kept in step by hand, and
//! which answer you get is the person's to choose — *"it seems like that should
//! be a user option instead of us deciding one way or the other."*
//!
//! ## ⚠ It is a PRESENTATION order, never a storage order
//!
//! [`present`] takes **spawn order** and returns what to draw. Spawn order is
//! the durable fact (`WindowManager::windows`, append-only, one entry per
//! instance ever opened) and nothing in here can reorder it. That split is the
//! reason flipping this setting cannot move a window between desks, cannot
//! change which window a remembered size belongs to, and cannot renumber
//! anything persisted — it changes what a *list* looks like and nothing else.

use crate::shell::windowing::window::WindowId;

/// Where a newly-opened window appears in every list of windows.
///
/// ⚠ **`First` and `Last`, not `Top` and `Bottom`.** The same preference has to
/// read correctly on four surfaces with four geometries — the top of a scrolling
/// column, the leading edge of a scrolling row, the start of a horizontal
/// taskbar, the head of a list — and *top* is wrong on two of them. The label a
/// person reads names the surface they are looking at; the value does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewWindowAt {
    /// Newest **first**: the top of the column, the leading edge of the row,
    /// the first taskbar button, the head of the list.
    ///
    /// The default, and it is the shipped behaviour of the surface that had an
    /// opinion: a scrolling column of things you just opened puts the newest
    /// where you are already looking, and the autofocus/scroll lands at the top
    /// rather than below the fold.
    #[default]
    First,
    /// Newest **last**: appended at the bottom, the trailing edge, the last
    /// button. What a chronological log does, and what the taskbar and the
    /// *Open Windows* list did before this preference existed.
    Last,
}

impl NewWindowAt {
    /// Stable key — what the settings entity stores, and the `data-neworder`
    /// attribute. Never translated.
    pub fn key(self) -> &'static str {
        match self {
            NewWindowAt::First => "first",
            NewWindowAt::Last => "last",
        }
    }

    /// Parse a stored key. An unknown value is the default rather than an
    /// error: this reads a persisted entity another build may have written, and
    /// a list order is never worth refusing to boot over.
    pub fn from_key(key: &str) -> NewWindowAt {
        match key {
            "last" => NewWindowAt::Last,
            _ => NewWindowAt::First,
        }
    }

    /// Both values, in the order the settings control offers them.
    pub const ALL: [NewWindowAt; 2] = [NewWindowAt::First, NewWindowAt::Last];

    /// The i18n key for this option's label in the settings control.
    pub fn label_key(self) -> &'static str {
        match self {
            NewWindowAt::First => "settings.new_window_at.first",
            NewWindowAt::Last => "settings.new_window_at.last",
        }
    }
}

/// Apply the preference: **spawn order in, presentation order out.**
///
/// The one function every surface calls, which is the whole mechanism. Callers
/// hand in `WindowManager::windows` filtered to the open ones — ascending spawn
/// order, oldest first — and draw what comes back.
///
/// ⚠ **Not `sort_by_key(|id| …)`.** A window id is *not* a spawn counter: the
/// durable window index hands a re-opened `(type, peer)` pair back **its own
/// previous id** (`WindowManager::claims`), so after a reload a freshly spawned
/// window can hold a lower id than one that was restored. Position in the
/// vector is the only honest record of what opened when, so this reverses a
/// sequence and never sorts one.
pub fn present(at: NewWindowAt, spawn_order: &[WindowId]) -> Vec<WindowId> {
    match at {
        NewWindowAt::First => spawn_order.iter().rev().copied().collect(),
        NewWindowAt::Last => spawn_order.to_vec(),
    }
}

/// The newest open window — **the last in spawn order**, not the highest id.
///
/// ⭐ Its own function because two unrelated callers want it and one of them was
/// getting it wrong: `windowing_mode::resolve_focus` adopts *"the newest open
/// window"* when it arrives in a one-at-a-time surface with nothing picked, and
/// the renderer decides which window is *newly opened* for rule 0. Both used
/// `.max()` over an id set, for the same reason `present` does not sort — and
/// `claims` makes id order and spawn order different sequences after any reload.
pub fn newest(spawn_order: &[WindowId]) -> Option<WindowId> {
    spawn_order.last().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_behaviour_the_column_shipped_with() {
        assert_eq!(NewWindowAt::default(), NewWindowAt::First);
    }

    #[test]
    fn keys_round_trip_and_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for a in NewWindowAt::ALL {
            assert_eq!(NewWindowAt::from_key(a.key()), a, "{a:?} did not round-trip");
            assert!(seen.insert(a.key()), "duplicate key {}", a.key());
        }
    }

    #[test]
    fn an_unknown_stored_key_falls_back_to_the_default() {
        for junk in ["", "top", "FIRST", "newest", "🪟"] {
            assert_eq!(NewWindowAt::from_key(junk), NewWindowAt::First, "{junk:?}");
        }
    }

    #[test]
    fn every_option_is_offered_and_has_a_distinct_label() {
        let mut seen = std::collections::HashSet::new();
        for a in NewWindowAt::ALL {
            assert!(seen.insert(a.label_key()), "duplicate label key for {a:?}");
        }
        assert_eq!(NewWindowAt::ALL.len(), 2);
    }

    #[test]
    fn newest_first_reverses_and_newest_last_does_not() {
        let spawn = [1u64, 2, 3, 4];
        assert_eq!(present(NewWindowAt::First, &spawn), vec![4, 3, 2, 1]);
        assert_eq!(present(NewWindowAt::Last, &spawn), vec![1, 2, 3, 4]);
    }

    /// ⭐ **The property that makes this safe to put in front of `Desks::sync`,
    /// `arrange` and the taskbar at once**: it is a permutation. No surface can
    /// lose a window or grow one by reading the preference.
    #[test]
    fn presenting_is_a_permutation_whatever_the_preference() {
        for at in NewWindowAt::ALL {
            for spawn in [vec![], vec![7u64], vec![3, 1, 2], vec![9, 9, 1]] {
                let out = present(at, &spawn);
                assert_eq!(out.len(), spawn.len(), "{at:?} {spawn:?}");
                let mut a = out.clone();
                let mut b = spawn.clone();
                a.sort_unstable();
                b.sort_unstable();
                assert_eq!(a, b, "{at:?} changed the SET, not just the order: {spawn:?}");
            }
        }
    }

    /// ⚠⚠ **The id-vs-spawn-order trap, as a test.** A reload hands a restored
    /// window its previous id, so a list in spawn order is not a list in id
    /// order — and a `sort()` here would silently claim window 9 is the newest
    /// when window 2 is the one that just opened.
    #[test]
    fn spawn_order_is_respected_even_when_the_ids_do_not_ascend() {
        // Shell was restored onto its old id 9; the Files window spawned after
        // it and took the next ordinal, 2.
        let spawn = [9u64, 2];
        assert_eq!(present(NewWindowAt::First, &spawn), vec![2, 9], "2 opened last");
        assert_eq!(newest(&spawn), Some(2));
    }

    #[test]
    fn the_newest_of_nothing_is_nothing() {
        assert_eq!(newest(&[]), None);
    }

    /// Applying the preference twice must not drift — the renderer calls this
    /// once per frame on a list that has not changed.
    #[test]
    fn presenting_is_stable_across_frames() {
        for at in NewWindowAt::ALL {
            let spawn = [1u64, 2, 3];
            assert_eq!(present(at, &spawn), present(at, &spawn), "{at:?}");
        }
    }

    /// ⚠ The key is a **CSS attribute value the stylesheet selects on**
    /// (`data-neworder`), in a file no compiler reads — the same contract, and
    /// the same failure mode, as `windowing_mode`'s three axis keys: a renamed
    /// key with no stylesheet change is a preference that silently does
    /// nothing. So the gate reads the stylesheet source.
    ///
    /// Only `last` is addressed: `first` is the default and is what the DOM
    /// already is (sections are prepended), so it needs no rule of its own.
    #[test]
    fn the_non_default_key_is_selected_on_by_the_stylesheet() {
        let css = include_str!("../dom/style.rs");
        let needle = format!("data-neworder=\"{}\"", NewWindowAt::Last.key());
        assert!(css.contains(&needle), "no stylesheet rule selects `{needle}`");
    }

    /// ⛔ **D18's enforcement point, the window-order instance** (AP62): one stored value, one pure
    /// function, **one caller per frame** handing the result to every surface. A second caller is a
    /// second decider — the shape that let six surfaces list the same windows two ways. So `present`
    /// has exactly one call in shipped code (`DomRenderer`'s frame, `dom/mod.rs`) and every surface
    /// draws from what it returned.
    ///
    /// Falsify: call `window_order::present(` anywhere else under `src/` outside a test.
    #[test]
    fn present_has_one_caller_per_frame_d18() {
        let mut calls = Vec::new();
        let mut stack = vec![std::path::PathBuf::from("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read src") {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("window_order.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    // Shipped code only: stop at the file's first `#[cfg(test)]` MODULE (not its first
                    // `#[cfg(test)]`, which a test-only item above shipped code would hide it behind).
                    let lines: Vec<&str> = text.lines().collect();
                    let end = (0..lines.len())
                        .find(|&i| {
                            lines[i].trim() == "#[cfg(test)]"
                                && lines.get(i + 1).is_some_and(|n| {
                                    let n = n.trim_start();
                                    n.starts_with("mod ") || n.starts_with("pub mod ") || n.starts_with("pub(crate) mod ")
                                })
                        })
                        .unwrap_or(lines.len());
                    for (n, line) in lines[..end].iter().enumerate() {
                        if !line.trim_start().starts_with("//") && line.contains("window_order::present(") {
                            calls.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        assert_eq!(calls.len(), 1, "D18/AP62: `present` is the one decider and has one caller, the frame's: {calls:?}");
        assert!(calls[0].contains("dom/mod.rs"), "the one caller moved — say where in this test: {calls:?}");
    }
}
