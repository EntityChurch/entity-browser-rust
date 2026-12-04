//! `tiling` — how [`crate::windowing_mode::WindowingMode::Tiled`] divides the
//! window area between the windows that are open.
//!
//! **This module is pure, and that is the whole design.** A layout is a
//! function from *(how many windows, which arrangement, how wide the main one
//! is)* to a list of rectangles in **fractions of the surface**. No DOM, no
//! peer, no tree, no pixels — the renderer multiplies these by the area it has
//! and writes four inline style properties. Everything that can be wrong here
//! is wrong in a way `make test` can see, which is the opposite of the six
//! defects desktop mode shipped (HANDOFF-2026-10-25-b §2).
//!
//! ## ⭐ Why named presets and not a split tree
//!
//! `RESEARCH-2026-10-25-a-TILING-PRIOR-ART` read i3, Hyprland, dwm, tmux and
//! FancyZones and the conclusion was an ordering: **a preset first, the tree
//! later.** A preset recomputes every rectangle from `n` alone, so it has no
//! insertion policy, no splitters, no collapse-on-close and no tree — the four
//! parts of a tiling WM that are actually hard. tmux ships exactly five of
//! these and most people never leave them.
//!
//! ⚠ **A preset is not a template, and conflating the two is how the ordering
//! argument gets confusing.** A preset arranges *the windows that happen to be
//! open*; it stores nothing about which windows those are. A **template** — a
//! named set of window *types* re-spawned into an arrangement — needs a desk to
//! hold it and is a later increment. This module is the first one on purpose:
//! it cannot be a template, so it does not have to answer any of a template's
//! questions.
//!
//! ## ⭐ And the tree has landed underneath, with nothing undone
//!
//! That ordering held. [`crate::parcel`] is the general case — a tree of slots —
//! and **an arrangement is now a generator for one**: [`parcel_for`] builds the
//! parcel and [`crate::parcel::Parcel::rects`] places it. The four
//! arrangements are each a one- or two-level parcel
//! (`DESIGN-2026-10-26-b` §2.6), so this module kept every one of its gates and
//! gained a stronger one: the general implementation is asserted **bit-for-bit
//! equal** to the one that shipped, which is retained below as a test oracle
//! (`the_parcel_reproduces_every_shipped_arrangement_bit_for_bit`).
//!
//! ## What a drag will do, when there is one
//!
//! Dragging a boundary is a later increment, and the decision is already taken
//! (research §3, confirmed by Zellij's shipped `is_swap_layout_dirty`): a drag
//! **writes a weight on a `Split` and marks the arrangement dirty** rather than
//! being discarded on the next preset application (tmux's answer). The place it
//! writes to now exists.

use crate::parcel::{Parcel, Presentation};

/// A rectangle in **fractions of the window area**, origin top-left.
///
/// Fractions and not pixels because the surface is a flex child that resizes
/// with the viewport and with the taskbar's presence: a percentage survives a
/// window resize with no recomputation and no resize listener at all. The
/// renderer is the only thing that knows how many pixels the area has, and it
/// never needs to tell this module.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl TileRect {
    /// The whole surface — one window's answer in every preset.
    pub const FULL: TileRect = TileRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    #[cfg(test)]
    fn from_edges(x0: f64, y0: f64, x1: f64, y1: f64) -> TileRect {
        TileRect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    /// Area, for the coverage gates. A layout that does not sum to 1 has either
    /// a gap or an overlap in it.
    #[cfg(test)]
    pub fn area(self) -> f64 {
        self.w * self.h
    }

    #[cfg(test)]
    fn overlaps(self, other: TileRect) -> bool {
        let x = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let y = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        x > 1e-9 && y > 1e-9
    }
}

/// A named arrangement.
///
/// ⛔ **Named by what a person SEES, never by an axis letter.** tmux's own
/// documentation calls its `horizontal`/`vertical` naming *"the most common
/// source of confusion"* — in `select-layout` they mean the direction panes
/// spread, in `split-window` they mean the split axis, and the two are
/// opposites (research §4). So: `Columns`, `Rows`, `MainLeft`, `Grid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TilePreset {
    /// Every window a full-height column, left to right. tmux's
    /// `even-horizontal`. **The default**, because it is the arrangement the
    /// request was phrased as — *"the file transfer and chat and peer
    /// connections all open … instead of jumping all around"*.
    #[default]
    Columns,
    /// Every window a full-width row, top to bottom. tmux's `even-vertical`.
    Rows,
    /// One window down the leading edge at [`main_fraction`] of the width, the
    /// rest stacked in a column beside it. dwm's master/stack and tmux's
    /// `main-vertical`.
    ///
    /// **The one that degrades gracefully**: at eight windows `Columns` is
    /// eight unusable slivers, while this is still one readable window plus a
    /// list.
    MainLeft,
    /// A near-square grid, rows filled left to right, the last row stretched to
    /// fill its width. tmux's `tiled`.
    Grid,
}

/// Narrowest the main window may be, as a fraction of the width.
pub const MAIN_MIN: f64 = 0.2;
/// Widest the main window may be.
pub const MAIN_MAX: f64 = 0.8;
/// The main window's share when nothing has been chosen.
pub const MAIN_DEFAULT: f64 = 0.6;

/// The main window's share, made safe to divide a surface by.
///
/// ⚠ **`f64::clamp` does NOT rescue a `NaN`** — it returns the `NaN` — and a
/// `NaN` reaching `style.setProperty` as `calc(NaN%)` makes the browser discard
/// the declaration *silently*. The window then has no geometry at all: present
/// in the DOM, invisible on screen, nothing logged. That is the same failure
/// shape as the 0×0 app frame rule 0 was earned on, so it gets a named
/// function rather than a clamp at the call site.
fn main_fraction(main: f64) -> f64 {
    if main.is_finite() {
        main.clamp(MAIN_MIN, MAIN_MAX)
    } else {
        MAIN_DEFAULT
    }
}

impl TilePreset {
    /// Stable key — what the settings entity stores. Never translated.
    pub fn key(self) -> &'static str {
        match self {
            TilePreset::Columns => "columns",
            TilePreset::Rows => "rows",
            TilePreset::MainLeft => "main-left",
            TilePreset::Grid => "grid",
        }
    }

    /// Parse a stored key. An unknown value is the default rather than an
    /// error, for the same reason [`crate::windowing_mode::WindowingMode::from_key`]
    /// does it: this reads a persisted entity another build wrote, and the safe
    /// direction is an arrangement that always works.
    pub fn from_key(key: &str) -> TilePreset {
        match key {
            "rows" => TilePreset::Rows,
            "main-left" => TilePreset::MainLeft,
            "grid" => TilePreset::Grid,
            _ => TilePreset::Columns,
        }
    }

    /// Every preset, in the order the settings control offers them and the
    /// order the taskbar button cycles through.
    pub const ALL: [TilePreset; 4] =
        [TilePreset::Columns, TilePreset::Rows, TilePreset::MainLeft, TilePreset::Grid];

    /// The i18n key for this preset's label.
    pub fn label_key(self) -> &'static str {
        match self {
            TilePreset::Columns => "settings.tile_preset.columns",
            TilePreset::Rows => "settings.tile_preset.rows",
            TilePreset::MainLeft => "settings.tile_preset.main_left",
            TilePreset::Grid => "settings.tile_preset.grid",
        }
    }

    /// The next preset, wrapping — the taskbar's one-button picker.
    ///
    /// A cycle and not a popup because switching arrangement is the thing a
    /// person does repeatedly while deciding, and a menu costs two clicks each
    /// time. The Settings control is the discoverable surface; this is the fast
    /// one, and both write the same stored value.
    pub fn next(self) -> TilePreset {
        let i = TilePreset::ALL.iter().position(|p| *p == self).unwrap_or(0);
        TilePreset::ALL[(i + 1) % TilePreset::ALL.len()]
    }
}

// ⛔ **`preset_rects` used to live here and is GONE (2026-10-26).** It was
// `parcel_for(…).rects()` with a zero guard, and once the renderer started
// going through [`crate::desk::Desk`] it had **no production caller left** —
// a public function whose only remaining callers were its own gates, which is
// the mirror D9's review question 5b says goes in the same arc as the thing
// that replaced it ("we demote it later" is the tell; there is no later).
//
// The equivalence gates it carried did not go with it: they now call
// `parcel_for(…).rects()` **directly**, through the test helper `rects` below,
// so the oracle comparison is against the path the renderer actually takes
// rather than against a shim beside it. The zero case moved with them —
// `parcel_for` answers `Parcel::Slot` for no windows, because a desk nobody
// has put a window on still has a place for one, and *that* is the assertion
// `an_empty_desk_is_one_slot_not_an_empty_layout` makes.

/// The [`Parcel`] a named arrangement divides a desk into for `n` windows.
///
/// **This is where an arrangement stops being a layout and becomes a
/// generator** (`DESIGN-2026-10-26-b` §2.6). Each of the four is one or two
/// levels of split, which is the evidence that the general model subsumes the
/// shipped one rather than replacing it.
///
/// `n == 0` is a single empty [`Parcel::Slot`] — a desk nobody has put a window
/// on still has a place for one, and that place is the backdrop (§4.6). ⚠ That
/// is the one case where the parcel and a *rectangle list* differ: rectangles
/// are per **window** and there are none; the parcel is per **desk** and it
/// has a slot.
pub fn parcel_for(preset: TilePreset, n: usize, main: f64) -> Parcel {
    // One window is the surface, in every arrangement. Not a special case so
    // much as the only answer: an arrangement divides *between* windows.
    if n <= 1 {
        return Parcel::Slot;
    }
    match preset {
        TilePreset::Columns => Parcel::even(Presentation::Row, n),
        TilePreset::Rows => Parcel::even(Presentation::Column, n),
        TilePreset::MainLeft => Parcel::split(
            Presentation::Row,
            // ⚠ `m` and `1.0 - m` — not `m` and `1.0`. The weights are the two
            // shares, and their sum is exactly 1.0 for every value
            // `main_fraction` can return, which is what makes the main window's
            // edge land on exactly `m`. Verified across the clamped range.
            vec![main_fraction(main), 1.0 - main_fraction(main)],
            vec![Parcel::Slot, Parcel::even(Presentation::Column, n - 1)],
        ),
        TilePreset::Grid => {
            // Near-square: as many columns as the square root, then as many
            // rows as that needs. The last row carries the remainder and its
            // cells are WIDER rather than leaving a hole — which is also why
            // `n = 3` comes out as the familiar two-on-top-one-below, and why
            // the rows are a `Column` of `Row`s with *unequal child counts*
            // rather than a grid primitive.
            let cols = ((n as f64).sqrt().ceil() as usize).max(1);
            let rows = n.div_ceil(cols);
            if rows == 1 {
                // Everything fits on one line: a bare row, not a one-child split.
                return Parcel::even(Presentation::Row, n);
            }
            let children = (0..rows)
                .map(|r| {
                    let first = r * cols;
                    Parcel::even(Presentation::Row, (n - first).min(cols))
                })
                .collect();
            Parcel::split(Presentation::Column, vec![1.0; rows], children)
        }
    }
}

/// The four inline CSS values for one tile, inset so neighbours have `gap_px`
/// between them and the surface has half that at its edges.
///
/// **A `calc()` and not a pixel box, deliberately.** Percentages are resolved
/// by the browser against the live containing block, so the layout survives a
/// viewport resize, the taskbar appearing, and the status bar growing a row,
/// with no measurement in Rust and no resize listener. The gap is subtracted in
/// pixels because a gap that scaled with the surface is not a gap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileCss {
    pub left: String,
    pub top: String,
    pub width: String,
    pub height: String,
}

/// Render one tile's geometry as CSS. Pure string formatting, gated below
/// because this is where a layout that is right in theory becomes a window in
/// the wrong place.
pub fn tile_css(r: TileRect, gap_px: f64) -> TileCss {
    let half = gap_px / 2.0;
    TileCss {
        left: format!("calc({:.4}% + {half}px)", r.x * 100.0),
        top: format!("calc({:.4}% + {half}px)", r.y * 100.0),
        width: format!("calc({:.4}% - {gap_px}px)", r.w * 100.0),
        height: format!("calc({:.4}% - {gap_px}px)", r.h * 100.0),
    }
}

/// ⭐ **The implementation that shipped on 2026-10-26, kept verbatim as a test
/// oracle and compiled only under `cfg(test)`.**
///
/// The renderer now composes [`parcel_for`] with [`Parcel::rects`]
/// (`DESIGN-2026-10-26-b` §5.1). Property gates alone would not have caught a
/// *plausible* change of arrangement — four even columns and four even rows both
/// cover the surface exactly — so the general model is held to the stronger
/// claim: **the same rectangles, bit for bit, for every input the shipped
/// version was ever asked for.**
///
/// ⚠ **Do not "simplify" this to call [`parcel_for`].** An oracle that
/// delegates to the thing it checks is a gate that cannot fail — AP-shaped, and
/// the reason this carries a comment instead of a `#[allow]`.
#[cfg(test)]
mod oracle {
    use super::{main_fraction, TilePreset, TileRect};

    pub fn preset_rects_v1(preset: TilePreset, n: usize, main: f64) -> Vec<TileRect> {
        if n == 0 {
            return Vec::new();
        }
        if n == 1 {
            return vec![TileRect::FULL];
        }
        let nf = n as f64;
        match preset {
            TilePreset::Columns => (0..n)
                .map(|i| TileRect::from_edges(i as f64 / nf, 0.0, (i + 1) as f64 / nf, 1.0))
                .collect(),
            TilePreset::Rows => (0..n)
                .map(|i| TileRect::from_edges(0.0, i as f64 / nf, 1.0, (i + 1) as f64 / nf))
                .collect(),
            TilePreset::MainLeft => {
                let m = main_fraction(main);
                let rest = n - 1;
                let restf = rest as f64;
                let mut out = Vec::with_capacity(n);
                out.push(TileRect::from_edges(0.0, 0.0, m, 1.0));
                for i in 0..rest {
                    out.push(TileRect::from_edges(m, i as f64 / restf, 1.0, (i + 1) as f64 / restf));
                }
                out
            }
            TilePreset::Grid => {
                let cols = (nf.sqrt().ceil() as usize).max(1);
                let rows = n.div_ceil(cols);
                let rowsf = rows as f64;
                let mut out = Vec::with_capacity(n);
                for r in 0..rows {
                    let first = r * cols;
                    let len = (n - first).min(cols);
                    let lenf = len as f64;
                    for c in 0..len {
                        out.push(TileRect::from_edges(
                            c as f64 / lenf,
                            r as f64 / rowsf,
                            (c + 1) as f64 / lenf,
                            (r + 1) as f64 / rowsf,
                        ));
                    }
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where each of `n` windows goes — **through the path the renderer takes.**
    ///
    /// This is what `preset_rects` used to be, minus its zero guard, and it
    /// lives in the test module because that is where its only callers are
    /// (see the note where the public function used to be). Keeping it here
    /// means every equivalence gate below compares `oracle::preset_rects_v1`
    /// against `parcel_for(…).rects()` itself, with nothing in between that
    /// could drift from production.
    ///
    /// ⚠ `n == 0` is the one case where a parcel and a *rectangle list* differ,
    /// and this helper is where the translation lives: `parcel_for` answers one
    /// empty `Slot` (a desk with no windows still has a place for one — the
    /// backdrop), while **rectangles are per window and there are none**. The
    /// difference is not smoothed over — `no_windows_is_still_one_slot_but_no_
    /// rectangles` asserts both halves of it directly.
    fn rects(preset: TilePreset, n: usize, main: f64) -> Vec<TileRect> {
        if n == 0 {
            return Vec::new();
        }
        parcel_for(preset, n, main).rects()
    }

    const EPS: f64 = 1e-9;

    /// ⭐⭐ **The gate the parcel increment rests on.** Every arrangement, every
    /// window count the shipped version was ever asked for, and every stored
    /// `main` a person or a corrupt entity could produce — the general tree
    /// model must place the windows in *exactly* the same rectangles as the
    /// four hand-written formulas it replaced.
    ///
    /// `TileRect`'s `PartialEq` is `f64` equality, so this is a bit-for-bit
    /// claim, not an epsilon one. That is deliberate: two of this module's own
    /// tests assert exact values (`0.6`, `calc(33.3333% …)`), and a 1-ulp drift
    /// in an edge is how a hairline of backdrop appears down the last column.
    #[test]
    fn the_parcel_reproduces_every_shipped_arrangement_bit_for_bit() {
        // Beyond the 0..=12 the other gates sweep: a desk can hold more.
        for p in TilePreset::ALL {
            for n in 0..=24usize {
                for main in [
                    MAIN_DEFAULT,
                    MAIN_MIN,
                    MAIN_MAX,
                    0.5,
                    1.0 / 3.0,
                    0.75,
                    0.0,
                    -5.0,
                    99.0,
                    f64::NAN,
                    f64::INFINITY,
                ] {
                    assert_eq!(
                        rects(p, n, main),
                        oracle::preset_rects_v1(p, n, main),
                        "{p:?} with {n} windows at main={main} is not the arrangement that shipped"
                    );
                }
            }
        }
    }

    /// And the composition is the whole of it: there is no geometry left in this
    /// module that the parcel does not produce.
    #[test]
    fn an_arrangement_is_exactly_its_parcel() {
        for p in TilePreset::ALL {
            for n in 1..=12usize {
                let parcel = parcel_for(p, n, MAIN_DEFAULT);
                assert_eq!(parcel.slot_count(), n, "{p:?}/{n} parcelled {parcel:?}");
                assert_eq!(parcel.rects(), rects(p, n, MAIN_DEFAULT), "{p:?}/{n}");
            }
        }
    }

    /// An undivided desk is one slot — the backdrop — even though no window has
    /// a rectangle on it yet. The parcel is per desk; the rects are per window.
    #[test]
    fn no_windows_is_still_one_slot_but_no_rectangles() {
        for p in TilePreset::ALL {
            // The desk has a place for a window…
            assert_eq!(parcel_for(p, 0, MAIN_DEFAULT), Parcel::Slot, "{p:?}");
            assert_eq!(parcel_for(p, 0, MAIN_DEFAULT).rects(), vec![TileRect::FULL], "{p:?}");
            // …and nothing to put in it. Both halves, because the `rects`
            // helper translates between them and a test that asserted only one
            // would let the translation drift.
            assert!(rects(p, 0, MAIN_DEFAULT).is_empty(), "{p:?}");
        }
    }

    fn all_presets_and_counts() -> impl Iterator<Item = (TilePreset, usize)> {
        TilePreset::ALL.into_iter().flat_map(|p| (0..=12usize).map(move |n| (p, n)))
    }

    #[test]
    fn every_window_gets_exactly_one_rectangle() {
        for (p, n) in all_presets_and_counts() {
            assert_eq!(
                rects(p, n, MAIN_DEFAULT).len(),
                n,
                "{p:?} with {n} windows returned the wrong number of tiles"
            );
        }
    }

    /// ⭐ The invariant that makes this a *layout*: the tiles cover the whole
    /// surface and none of them overlap. A gap is a stripe of backdrop where a
    /// window should be; an overlap is a window nobody can click.
    #[test]
    fn the_tiles_cover_the_surface_exactly_and_never_overlap() {
        for (p, n) in all_presets_and_counts() {
            let rects = rects(p, n, MAIN_DEFAULT);
            if n == 0 {
                continue;
            }
            let area: f64 = rects.iter().map(|r| r.area()).sum();
            assert!(
                (area - 1.0).abs() < 1e-9,
                "{p:?} with {n} windows covers {area} of the surface, not 1.0"
            );
            for (i, a) in rects.iter().enumerate() {
                for (j, b) in rects.iter().enumerate().skip(i + 1) {
                    assert!(
                        !a.overlaps(*b),
                        "{p:?}/{n}: tile {i} {a:?} overlaps tile {j} {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn no_tile_leaves_the_surface() {
        for (p, n) in all_presets_and_counts() {
            for (i, r) in rects(p, n, MAIN_DEFAULT).iter().enumerate() {
                assert!(
                    r.x >= -EPS
                        && r.y >= -EPS
                        && r.x + r.w <= 1.0 + EPS
                        && r.y + r.h <= 1.0 + EPS
                        && r.w > EPS
                        && r.h > EPS,
                    "{p:?}/{n} tile {i} is outside or empty: {r:?}"
                );
            }
        }
    }

    /// One window is the surface, whatever the arrangement says. A single
    /// window shrunk into a 60% column because the preset is `MainLeft` would
    /// read as a bug, not as a layout.
    #[test]
    fn a_single_window_fills_the_surface_in_every_preset() {
        for p in TilePreset::ALL {
            assert_eq!(rects(p, 1, MAIN_DEFAULT), vec![TileRect::FULL], "{p:?}");
        }
    }

    #[test]
    fn nothing_open_is_no_tiles() {
        for p in TilePreset::ALL {
            assert_eq!(
                parcel_for(p, 0, MAIN_DEFAULT).rects(),
                vec![TileRect::FULL],
                "{p:?}: no windows is ONE empty slot — the backdrop — not an empty layout"
            );
        }
    }

    #[test]
    fn columns_run_left_to_right_at_full_height() {
        let r = rects(TilePreset::Columns, 3, MAIN_DEFAULT);
        assert!(r.windows(2).all(|w| w[0].x < w[1].x), "columns must ascend: {r:?}");
        assert!(r.iter().all(|t| t.y == 0.0 && t.h == 1.0), "{r:?}");
        // ⚠ The far edge must land exactly on 1.0 — see `Parcel::rects`.
        let last = r.last().unwrap();
        assert_eq!(last.x + last.w, 1.0, "a hairline of backdrop down the last column");
    }

    #[test]
    fn rows_run_top_to_bottom_at_full_width() {
        let r = rects(TilePreset::Rows, 4, MAIN_DEFAULT);
        assert!(r.windows(2).all(|w| w[0].y < w[1].y), "rows must descend: {r:?}");
        assert!(r.iter().all(|t| t.x == 0.0 && t.w == 1.0), "{r:?}");
        let last = r.last().unwrap();
        assert_eq!(last.y + last.h, 1.0);
    }

    #[test]
    fn main_left_puts_the_first_window_down_the_leading_edge() {
        let r = rects(TilePreset::MainLeft, 3, 0.6);
        assert_eq!(r[0], TileRect { x: 0.0, y: 0.0, w: 0.6, h: 1.0 });
        // The other two share the remaining 40% as a stacked column.
        assert!(r[1..].iter().all(|t| (t.x - 0.6).abs() < EPS && (t.w - 0.4).abs() < EPS), "{r:?}");
        assert!(r[1].y < r[2].y);
    }

    /// ⭐ A stored fraction is person-supplied data. `0.0` would draw a main
    /// window with no width — which looks exactly like a window that failed to
    /// open, the same confusion rule 0 of `resolve_focus` was earned on.
    #[test]
    fn the_main_fraction_is_clamped_however_absurd_the_stored_value() {
        for (given, want) in [(0.0, MAIN_MIN), (-5.0, MAIN_MIN), (1.0, MAIN_MAX), (99.0, MAIN_MAX)]
        {
            let r = rects(TilePreset::MainLeft, 2, given);
            assert!(
                (r[0].w - want).abs() < EPS,
                "main={given} gave width {} not {want}",
                r[0].w
            );
        }
    }

    /// `f64::NAN.clamp(..)` returns NaN, which would reach the stylesheet as
    /// `calc(NaN%)` and silently drop the declaration — a window with no
    /// geometry at all. The clamp alone does not save us; this pins that it
    /// does not happen.
    #[test]
    fn a_nan_main_fraction_does_not_produce_a_nan_rectangle() {
        for r in rects(TilePreset::MainLeft, 3, f64::NAN) {
            assert!(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite(), "{r:?}");
        }
    }

    /// The familiar shape, and the reason the last row stretches: three windows
    /// in a grid is two on top and one wide below, not two plus a hole.
    #[test]
    fn a_grid_of_three_is_two_on_top_and_one_wide_below() {
        let r = rects(TilePreset::Grid, 3, MAIN_DEFAULT);
        assert_eq!(r[0], TileRect { x: 0.0, y: 0.0, w: 0.5, h: 0.5 });
        assert_eq!(r[1], TileRect { x: 0.5, y: 0.0, w: 0.5, h: 0.5 });
        assert_eq!(r[2], TileRect { x: 0.0, y: 0.5, w: 1.0, h: 0.5 });
    }

    #[test]
    fn a_grid_of_four_is_a_square() {
        let r = rects(TilePreset::Grid, 4, MAIN_DEFAULT);
        assert!(r.iter().all(|t| (t.w - 0.5).abs() < EPS && (t.h - 0.5).abs() < EPS), "{r:?}");
    }

    /// The grid must stay near-square rather than degenerating into one row or
    /// one column as `n` grows — that is the whole reason to prefer it at high
    /// counts.
    #[test]
    fn the_grid_stays_near_square() {
        for n in 2..=16usize {
            let r = rects(TilePreset::Grid, n, MAIN_DEFAULT);
            let rows = r.iter().map(|t| format!("{:.6}", t.y)).collect::<std::collections::HashSet<_>>().len();
            let cols = n.div_ceil(rows);
            assert!(
                cols <= rows + 1 && rows <= cols + 1,
                "{n} windows gave {rows}x{cols}, which is not near-square"
            );
        }
    }

    #[test]
    fn a_layout_is_a_pure_function_of_its_inputs() {
        for (p, n) in all_presets_and_counts() {
            assert_eq!(rects(p, n, 0.42), rects(p, n, 0.42), "{p:?}/{n} drifted");
        }
    }

    // -- the stored key ------------------------------------------------------

    #[test]
    fn keys_round_trip_and_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for p in TilePreset::ALL {
            assert_eq!(TilePreset::from_key(p.key()), p, "{p:?} did not round-trip");
            assert!(seen.insert(p.key()), "duplicate key {}", p.key());
        }
    }

    #[test]
    fn an_unknown_stored_key_falls_back_to_the_default() {
        for junk in ["", "COLUMNS", "bsp", "main_left", "side-by-side", "🧱"] {
            assert_eq!(TilePreset::from_key(junk), TilePreset::default(), "{junk:?}");
        }
    }

    #[test]
    fn the_default_is_the_arrangement_that_was_asked_for() {
        assert_eq!(TilePreset::default(), TilePreset::Columns);
    }

    #[test]
    fn cycling_visits_every_preset_and_returns() {
        let mut p = TilePreset::default();
        let mut seen = vec![p];
        for _ in 1..TilePreset::ALL.len() {
            p = p.next();
            assert!(!seen.contains(&p), "cycle repeated {p:?} early: {seen:?}");
            seen.push(p);
        }
        assert_eq!(p.next(), TilePreset::default(), "the cycle must wrap");
        assert_eq!(seen.len(), TilePreset::ALL.len());
    }

    #[test]
    fn every_preset_has_a_distinct_label_key() {
        let keys: std::collections::HashSet<_> =
            TilePreset::ALL.iter().map(|p| p.label_key()).collect();
        assert_eq!(keys.len(), TilePreset::ALL.len());
    }

    // -- the CSS -------------------------------------------------------------

    #[test]
    fn a_full_tile_is_the_whole_surface_less_the_gap() {
        let css = tile_css(TileRect::FULL, 4.0);
        assert_eq!(css.left, "calc(0.0000% + 2px)");
        assert_eq!(css.top, "calc(0.0000% + 2px)");
        assert_eq!(css.width, "calc(100.0000% - 4px)");
        assert_eq!(css.height, "calc(100.0000% - 4px)");
    }

    #[test]
    fn the_second_of_three_columns_starts_a_third_of_the_way_across() {
        let r = rects(TilePreset::Columns, 3, MAIN_DEFAULT);
        let css = tile_css(r[1], 4.0);
        assert_eq!(css.left, "calc(33.3333% + 2px)");
        assert_eq!(css.width, "calc(33.3333% - 4px)");
    }

    /// Every emitted value has to be something a browser will accept. A `NaN`
    /// or an `inf` reaching `style.setProperty` is dropped silently, and a
    /// window with no geometry is invisible with nothing logged.
    #[test]
    fn no_preset_can_emit_css_a_browser_would_discard() {
        for (p, n) in all_presets_and_counts() {
            for r in rects(p, n, f64::NAN) {
                let css = tile_css(r, 4.0);
                for v in [&css.left, &css.top, &css.width, &css.height] {
                    assert!(
                        !v.contains("NaN") && !v.contains("inf"),
                        "{p:?}/{n} emitted {v}"
                    );
                }
            }
        }
    }

    /// The gap is a decoration; the LAYOUT is the percentage. A zero gap must
    /// still be valid CSS so the renderer never has to special-case it.
    #[test]
    fn a_zero_gap_is_still_valid_css() {
        let css = tile_css(TileRect::FULL, 0.0);
        assert_eq!(css.left, "calc(0.0000% + 0px)");
        assert_eq!(css.width, "calc(100.0000% - 0px)");
    }
}
