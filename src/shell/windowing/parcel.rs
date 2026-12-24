//! `parcel` — how a desk is divided into **slots**, and where each slot is.
//!
//! **This module is pure, and it is the general case of [`crate::shell::windowing::tiling`].** A
//! parcel is a tree: a `Slot` is a leaf, a `Split` divides its area between its
//! children. [`Parcel::rects`] turns one into a list of rectangles in fractions
//! of the surface — the same `Vec<TileRect>` the four named arrangements
//! produce, because *they are parcels* ([`crate::shell::windowing::tiling::parcel_for`]).
//!
//! ## ⭐ Why a slot is not a window
//!
//! `DESIGN-2026-10-26-b` §1.2, and it is the whole reason this type exists. From
//! the i3 FAQ: *"when a container becomes empty, i3 closes it and redraws right
//! then — so you can't create truly empty containers to hold space; the
//! placeholder **window** is what keeps the slot alive."* Every bit of pain in
//! i3's layout restore (hand-written swallow criteria over `class` / `title`,
//! placeholders that spawn at the wrong end of the workspace, apps that rename
//! themselves and defeat matching) is the cost of faking a thing i3's model does
//! not have: **a place that exists with nothing in it.**
//!
//! Here a slot is a tree node and costs nothing to leave empty. ⇒ So this type
//! carries **no window reference at all** — a `Slot` is pure geometry, and
//! *which* window is in it is an assignment held beside the parcel, by window
//! id (`desk.rs`'s occupancy). `DESIGN-2026-10-26-a` §1.2 proposed
//! `(type_name, peer_id)`; that key cannot tell two Apps windows apart (`B-259`).
//! That split is deliberate: a parcel stays a plain value you can compare,
//! store and test, and a desk with no windows still has its slots.
//!
//! ## What is NOT here yet, and where it lands
//!
//! [`Presentation`] has two variants because two are *built*. The other two
//! are not presentations of a *parcel* at all — they are the other two values
//! of the shell's **layout axis** (`crate::shell::windowing::windowing_mode::Layout`), which is
//! where `DESIGN-2026-10-26-b` §5.2 put them:
//!
//! | i3 calls it | we call it | where it lives |
//! |---|---|---|
//! | `tabbed` / `stacked` | `Layout::One` | `crate::shell::windowing::windowing_mode` |
//! | — | `Layout::Scroll` | `crate::shell::windowing::windowing_mode` |
//!
//! ⛔ **Occupancy is still not here**, by design (above): who is in a slot is
//! [`crate::shell::windowing::desk::Desk`]'s business, and this module cannot tell an occupied
//! slot from an empty one. Overflow to another desk, the minimum-tile cap and
//! `Insertion::AutoSplit` are later increments (`DESIGN-2026-10-26-b` §4).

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
    pub(crate) fn from_edges(x0: f64, y0: f64, x1: f64, y1: f64) -> TileRect {
        TileRect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    /// Area, for the coverage gates. A layout that does not sum to 1 has either
    /// a gap or an overlap in it.
    #[cfg(test)]
    pub(crate) fn area(self) -> f64 {
        self.w * self.h
    }

    #[cfg(test)]
    pub(crate) fn overlaps(self, other: TileRect) -> bool {
        let x = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let y = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        x > 1e-9 && y > 1e-9
    }
}

/// How a [`Parcel::Split`] arranges its children.
///
/// One container kind with a presentation mode, after i3's tree migration —
/// which its own documentation warns is painful to adopt late, and cheap now
/// (`RESEARCH-2026-10-26-a` §4). The Godot seat has already made this exact
/// move, from four node types to one container plus a layout string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    /// Children left to right, each full height.
    Row,
    /// Children top to bottom, each full width.
    Column,
}

/// Which side of a slot a new slot goes on.
///
/// ⭐ **Named by where the person SEES the new tile appear, not by the axis it
/// divides.** tmux's `split-window -h`/`-v` is its own documented source of
/// confusion (`RESEARCH-2026-10-25-a` §4) — *horizontal* names the boundary in
/// one tool and the resulting arrangement in the next. `Right` cannot be read
/// two ways, and it is also the glyph on the button (`→`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    /// The axis this divides, and whether the new slot comes **after** the
    /// target in document order.
    pub fn axis(self) -> (Presentation, bool) {
        match self {
            Dir::Left => (Presentation::Row, false),
            Dir::Right => (Presentation::Row, true),
            Dir::Up => (Presentation::Column, false),
            Dir::Down => (Presentation::Column, true),
        }
    }

    /// Every direction, in the order the button strip offers them — reading
    /// order, which is also the arrow-key cross: left, up, down, right.
    pub const ALL: [Dir; 4] = [Dir::Left, Dir::Up, Dir::Down, Dir::Right];

    /// The glyph on the button: a square with **this side** shaded, which
    /// depicts the *result* rather than a direction. Language-neutral; the
    /// tooltip and the `aria-label` are translated.
    ///
    /// ⛔ **These were `← ↑ ↓ →` for one commit, and arrows were WRONG twice
    /// over** (changed 2026-10-26, caught by two e2e failures bisected to the
    /// commit that introduced them):
    ///
    /// 1. ⭐ **In a window header, `←` already means *back*.** The app player's
    ///    back button is a button in the same section whose text is `← Apps`.
    ///    Putting `←` on a chrome control beside it is one word for two things
    ///    — the exact vocabulary collision this whole design was written to
    ///    avoid (`DESIGN-2026-10-26-b` §3), committed in the design's own
    ///    implementation.
    /// 2. ⚠ And it was not only a reading: **thirteen e2e sites find the back
    ///    button as "the first button in this section whose text starts with
    ///    `←`"**, and the header comes first in DOM order — so the strip
    ///    silently hijacked all of them. Two of those tests went red, passed
    ///    at the parent commit, and the repair is this function rather than
    ///    thirteen selectors: *needing to rewrite a reasonable existing test
    ///    to accommodate your design is the signal to change the design*
    ///    (`windows-state-and-hydration`, earned on B-19b).
    ///
    /// ⇒ A half-shaded square cannot be read as navigation, and nothing else
    /// on the surface uses one. The same four glyphs also say *what you get*
    /// instead of *which way you are going*, which is what the button does.
    pub fn glyph(self) -> &'static str {
        match self {
            // ◧ / ◨ — square with left / right half black.
            Dir::Left => "\u{25e7}",
            Dir::Right => "\u{25e8}",
            // ⬒ / ⬓ — square with top / bottom half black.
            Dir::Up => "\u{2b12}",
            Dir::Down => "\u{2b13}",
        }
    }

    /// Stable key — the `data-dir` attribute a probe matches on. Never
    /// translated.
    pub fn key(self) -> &'static str {
        match self {
            Dir::Left => "left",
            Dir::Right => "right",
            Dir::Up => "up",
            Dir::Down => "down",
        }
    }

    /// The i18n key for this direction's tooltip on the split strip.
    pub fn label_key(self) -> &'static str {
        match self {
            Dir::Left => "parcel.split.left",
            Dir::Right => "parcel.split.right",
            Dir::Up => "parcel.split.up",
            Dir::Down => "parcel.split.down",
        }
    }
}

/// The least share of its own split's area a tile may be dragged down to.
///
/// A share and not a pixel count, because this module has no pixels (see
/// [`Parcel::rects`]). 5% of the parent is small enough never to be in the way
/// and large enough that the tile still has a visible edge to drag back.
pub const MIN_SHARE: f64 = 0.05;

/// One **line between two adjacent tiles** — what a resize handle is attached
/// to. Produced by [`Parcel::boundaries`], spent by [`Parcel::resize`].
///
/// ⚠ **It identifies a boundary by its SPLIT, not by the tiles it separates.**
/// [`Self::key`] is therefore stable while the boundary *moves*, which is what
/// lets the renderer keep one element alive across a drag instead of rebuilding
/// it under the pointer — the exact failure the window grip needed
/// `HOLD_STALE_MS` to survive (`crate::shell::windowing::window_size`).
#[derive(Debug, Clone, PartialEq)]
pub struct Boundary {
    /// Child indices from the root to the [`Parcel::Split`] that owns this
    /// line. Empty means the root split itself.
    pub path: Vec<usize>,
    /// The line sits between children `edge` and `edge + 1`.
    pub edge: usize,
    /// The axis the owning split divides: a [`Presentation::Row`] boundary is a
    /// **vertical** line you drag left and right.
    pub presentation: Presentation,
    /// The owning split's whole area, in fractions of the surface.
    pub area: TileRect,
    /// Where the line sits inside [`Self::area`], `0.0..1.0` along the axis.
    pub pos: f64,
}

impl Boundary {
    /// The line as a rectangle in surface fractions — **zero thickness**, so a
    /// renderer decides how fat the grab target is without this module knowing
    /// about pixels.
    pub fn line(&self) -> TileRect {
        match self.presentation {
            Presentation::Row => TileRect {
                x: self.area.x + self.pos * self.area.w,
                y: self.area.y,
                w: 0.0,
                h: self.area.h,
            },
            Presentation::Column => TileRect {
                x: self.area.x,
                y: self.area.y + self.pos * self.area.h,
                w: self.area.w,
                h: 0.0,
            },
        }
    }

    /// A stable identity for this boundary, unchanged by moving it.
    ///
    /// ⭐ **Deliberately not a function of [`Self::pos`].** The renderer
    /// compares the frame's keys against the handles it already has and
    /// *repositions* rather than rebuilding when they match — so a divider
    /// element survives its own drag. Including the position would make every
    /// pointer move destroy the element under the pointer.
    pub fn key(&self) -> String {
        let mut k = String::with_capacity(self.path.len() * 2 + 4);
        for i in &self.path {
            k.push_str(&i.to_string());
            k.push('.');
        }
        k.push('#');
        k.push_str(&self.edge.to_string());
        k
    }

    /// Whether a handle built for `self` can stand for `other`: the same line of the same split,
    /// **dividing the same axis**.
    ///
    /// ⛔ **The [`Self::key`] alone is not enough** (operator, 12-21: after switching the tiles from
    /// columns to rows, *"the little bars to change the window size … were still operating, and one
    /// of them got locked in"*). A key names a line by its split and edge, so three columns and
    /// three rows have the same keys. Matching on the key alone kept the column handles over the
    /// rows: each kept its old axis, cursor and orientation, and dragging it moved the line along
    /// the wrong axis.
    pub fn same_handle(&self, other: &Boundary) -> bool {
        self.path == other.path && self.edge == other.edge && self.presentation == other.presentation
    }

    /// Where a drag in surface fractions puts this boundary's `pos`.
    ///
    /// `along` is the pointer's position on the divided axis as a fraction of
    /// the **whole surface** — which is what a renderer can measure from one
    /// bounding box — and this converts it into the fraction of the *parent*
    /// that [`Parcel::resize`] wants. A zero-extent area (a degenerate parcel,
    /// or a surface not laid out yet) yields `None` rather than an infinity.
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // deliberate: a NaN must take the early return, which the flipped comparison would not
    pub fn pos_from_surface(&self, along: f64) -> Option<f64> {
        let (origin, extent) = match self.presentation {
            Presentation::Row => (self.area.x, self.area.w),
            Presentation::Column => (self.area.y, self.area.h),
        };
        if !(extent > 0.0) || !along.is_finite() {
            return None;
        }
        Some((along - origin) / extent)
    }
}

/// A desk's division into slots.
///
/// **Invariant: every parcel has at least one slot.** There is no empty parcel —
/// a desk nobody has divided is one `Slot` (which is also the backdrop,
/// `DESIGN-2026-10-26-b` §4.6). A `Split` with no children cannot be produced by
/// anything here, and [`Parcel::rects`] treats one as contributing nothing
/// rather than panicking, because this value may one day be decoded from an
/// entity another build wrote.
#[derive(Debug, Clone, PartialEq)]
pub enum Parcel {
    /// A place a window can be. Occupied or empty — this type cannot tell, by
    /// design (see the module docs).
    Slot,
    /// An area divided between children, in the given proportion.
    Split {
        presentation: Presentation,
        /// One **weight** per child, any positive scale. Weights and not
        /// fractions so that `n` equal children are `n` weights of `1.0`, whose
        /// edges come out as `i / n` **exactly** — see [`Parcel::rects`].
        weights: Vec<f64>,
        children: Vec<Parcel>,
    },
}

impl Parcel {
    /// `n` equal slots, side by side or stacked.
    ///
    /// `n == 1` is a bare [`Parcel::Slot`] and not a one-child split: a single
    /// window fills the surface in every arrangement, and a split with one child
    /// is a node with nothing to divide.
    pub fn even(presentation: Presentation, n: usize) -> Parcel {
        if n <= 1 {
            return Parcel::Slot;
        }
        Parcel::Split {
            presentation,
            weights: vec![1.0; n],
            children: vec![Parcel::Slot; n],
        }
    }

    /// A split with explicit weights. One weight per child.
    pub fn split(presentation: Presentation, weights: Vec<f64>, children: Vec<Parcel>) -> Parcel {
        Parcel::Split { presentation, weights, children }
    }

    /// How many slots this parcel has. The number of windows it can hold.
    pub fn slot_count(&self) -> usize {
        match self {
            Parcel::Slot => 1,
            Parcel::Split { children, .. } => children.iter().map(Parcel::slot_count).sum(),
        }
    }

    /// The deepest nesting and the most slots a parcel read back from the tree
    /// may have. Nothing on screen gets near either (a slot below
    /// [`crate::shell::windowing::desk::MinTile`] is unusable long before); they bound
    /// what a decoder will walk, so a corrupt or hostile record costs a refusal
    /// rather than a stack.
    pub const MAX_DEPTH: usize = 32;
    pub const MAX_SLOTS: usize = 256;

    /// Is this a parcel every function here can be handed? Every split has
    /// children, one positive finite weight per child, and the whole is within
    /// [`Self::MAX_DEPTH`] / [`Self::MAX_SLOTS`].
    ///
    /// Nothing built here can fail it; it exists for a parcel **decoded from an
    /// entity**, which is the case the type's invariant note names
    /// (*"this value may one day be decoded from an entity another build
    /// wrote"*). That day is `crate::shell::windowing::window_layout`.
    pub fn is_well_formed(&self) -> bool {
        fn walk(p: &Parcel, depth: usize, slots: &mut usize) -> bool {
            if depth > Parcel::MAX_DEPTH {
                return false;
            }
            match p {
                Parcel::Slot => {
                    *slots += 1;
                    *slots <= Parcel::MAX_SLOTS
                }
                Parcel::Split { weights, children, .. } => {
                    !children.is_empty()
                        && weights.len() == children.len()
                        && weights.iter().all(|w| w.is_finite() && *w > 0.0)
                        && children.iter().all(|c| walk(c, depth + 1, slots))
                }
            }
        }
        let mut slots = 0;
        walk(self, 0, &mut slots)
    }

    /// Divide slot `index` in two, putting the new slot on the given side.
    ///
    /// Returns the **document-order index of the new slot**, which is what the
    /// caller needs to keep an occupancy list in step — see
    /// [`crate::shell::windowing::desk::Desk::split`], which inserts a `None` at exactly this
    /// index so every window stays in the slot it was already in.
    ///
    /// ⭐ **Two rules, and the first one is `DESIGN-2026-10-26-b` §2.2's whole
    /// argument for an n-ary tree:**
    ///
    /// 1. **Along the axis the parent already divides, the new slot is a
    ///    SIBLING, not a nested pair.** Splitting a column out of a row of four
    ///    gives a row of five, which is what makes a later resize redistribute
    ///    between neighbours instead of between tree levels. i3's own migration
    ///    note is the cited reason to get this right before tabs exist.
    /// 2. **Across that axis it nests**, because there is nothing else it could
    ///    do: a row cannot hold a top-and-bottom pair without a child.
    ///
    /// ⚠ **The division is LOCAL: only the slot you pointed at changes size.**
    /// The new slot takes half of the target's weight and no sibling moves.
    /// The alternative (re-even the whole parent) was rejected because the
    /// surface has to teach itself — you pointed at one tile, so one tile
    /// becomes two, and the three untouched columns beside it staying put is
    /// what makes that legible.
    ///
    /// `None` if `index` is out of range; otherwise the parcel is modified.
    pub fn split_slot(&mut self, index: usize, dir: Dir) -> Option<usize> {
        if index >= self.slot_count() {
            return None;
        }
        let (presentation, after) = dir.axis();
        // An undivided parcel has no parent to insert into, so the root
        // becomes the split. This is also the operator's first-ever split.
        if matches!(self, Parcel::Slot) {
            *self = Parcel::Split {
                presentation,
                weights: vec![1.0, 1.0],
                children: vec![Parcel::Slot, Parcel::Slot],
            };
            return Some(usize::from(after));
        }
        let mut base = 0usize;
        self.insert_beside(index, &mut base, presentation, after)
    }

    /// Walk to the split that OWNS slot `index` and insert beside it there.
    ///
    /// A `Slot` cannot split itself — it has no weights vector and no idea
    /// which axis it sits on — so the recursion is written from the parent's
    /// point of view and the root case is handled by the caller above.
    fn insert_beside(
        &mut self,
        target: usize,
        base: &mut usize,
        presentation: Presentation,
        after: bool,
    ) -> Option<usize> {
        let Parcel::Split { presentation: axis, weights, children } = self else {
            return None;
        };
        // ⚠ Normalize before mutating, not after. `safe_weights` repairs a bad
        // vector on the way to the *screen*; this repairs it on the way into
        // the *tree*, because `weights.insert(at, _)` on a short vector either
        // panics or silently stores a parcel whose weights no longer line up
        // with its children. A parcel can be decoded from an entity another
        // build wrote, so the hostile shape has to be handled here too.
        if weights.len() != children.len() {
            *weights = vec![1.0; children.len()];
        }
        let axis = *axis;
        for i in 0..children.len() {
            let child_first = *base;
            let count = children[i].slot_count();
            if matches!(children[i], Parcel::Slot) {
                if child_first == target {
                    // The new slot lands immediately before or after the
                    // target in document order — the same answer whether this
                    // is a sibling insert or a nest, which is why the caller
                    // can treat the two uniformly.
                    let new_index = if after { target + 1 } else { target };
                    if axis == presentation {
                        // Rule 1: a sibling at this level.
                        let half = weights[i] / 2.0;
                        weights[i] = half;
                        let at = if after { i + 1 } else { i };
                        weights.insert(at, half);
                        children.insert(at, Parcel::Slot);
                    } else {
                        // Rule 2: nest, keeping the parent's weight for the
                        // pair so the surrounding tiles do not move.
                        children[i] = Parcel::Split {
                            presentation,
                            weights: vec![1.0, 1.0],
                            children: vec![Parcel::Slot, Parcel::Slot],
                        };
                    }
                    return Some(new_index);
                }
                *base += 1;
            } else if target < child_first + count {
                return children[i].insert_beside(target, base, presentation, after);
            } else {
                *base += count;
            }
        }
        None
    }

    /// Remove slot `index`, giving its area to a neighbour.
    ///
    /// `false` — and nothing changed — if the index is out of range or this is
    /// the **last** slot: a parcel always has at least one (the module docs'
    /// invariant, and the undivided desk is that one slot).
    ///
    /// ⭐ **The freed area is not redistributed, because a weight is a RATIO.**
    /// Dropping the weight and leaving every survivor untouched *is*
    /// proportional redistribution — `[1, 0.5, 0.5]` minus the middle is
    /// `[1, 0.5]`, which lays out as ⅔ : ⅓ — so every remaining tile grows by
    /// its own share with no arithmetic at all, and the surface stays covered
    /// (gated by `removing_any_slot_leaves_the_surface_covered`). The version
    /// before this one added the weight to the previous sibling, which made
    /// *removing a slot shrink a window nobody had touched*, and made the
    /// result depend on which arrow had created the slot.
    ///
    /// ⚠ **So removal is not a bit-for-bit undo of [`Self::split_slot`], and
    /// deliberately is not.** Recovering "which sibling was I split from" would
    /// mean inferring it from the weights, which is **D25**'s exact
    /// prohibition — a heuristic on a value is not provenance. What IS
    /// guaranteed, and gated: the **shape** returns (no one-child node is left
    /// behind — a split holding one child is replaced by that child), a
    /// **nested** split round-trips exactly, and the four directions are
    /// **symmetric** under removal, so there is no asymmetry to discover.
    pub fn remove_slot(&mut self, index: usize) -> bool {
        if index >= self.slot_count() || self.slot_count() <= 1 {
            return false;
        }
        let mut base = 0usize;
        self.remove_at(index, &mut base)
    }

    fn remove_at(&mut self, target: usize, base: &mut usize) -> bool {
        let mut removed = false;
        if let Parcel::Split { weights, children, .. } = self {
            if weights.len() != children.len() {
                *weights = vec![1.0; children.len()];
            }
            for i in 0..children.len() {
                let child_first = *base;
                let count = children[i].slot_count();
                if matches!(children[i], Parcel::Slot) {
                    if child_first == target {
                        // The weight goes nowhere: see the doc comment. The
                        // survivors keep their ratios and therefore grow.
                        weights.remove(i);
                        children.remove(i);
                        removed = true;
                        break;
                    }
                    *base += 1;
                } else if target < child_first + count {
                    removed = children[i].remove_at(target, base);
                    break;
                } else {
                    *base += count;
                }
            }
        }
        // Outside the borrow: a split with one child is that child.
        if removed {
            if let Parcel::Split { children, .. } = self {
                if children.len() == 1 {
                    let only = children.remove(0);
                    *self = only;
                }
            }
        }
        removed
    }

    /// Where every slot is, in **fractions of the surface**, in document order.
    ///
    /// Exactly [`Parcel::slot_count`] long. Fractions and not pixels for the same
    /// reason [`crate::shell::windowing::tiling`] uses them: the browser resolves a percentage
    /// against the live containing block, so a layout survives a viewport resize
    /// and the taskbar appearing with no measurement in Rust and no resize
    /// listener.
    ///
    /// ⚠ **The arithmetic is load-bearing and is not the obvious spelling.**
    /// A child's edges are `cumulative_weight / total_weight`, and its size is
    /// the *difference* of two edges — never an accumulated sum of sizes.
    /// Summing sizes drifts (`0.2 + 0.2 + 0.2 != 0.6` in binary floating point),
    /// which is a visible hairline of backdrop between tiles; and dividing by
    /// the total is what makes `n` weights of `1.0` produce `i / n` **bit-for-bit
    /// identical** to computing `i as f64 / n as f64` directly. The last edge is
    /// pinned to `1.0` so the final tile always reaches the far edge exactly.
    pub fn rects(&self) -> Vec<TileRect> {
        let mut out = Vec::with_capacity(self.slot_count());
        self.place(TileRect::FULL, &mut out);
        out
    }

    /// Every **boundary** between two adjacent tiles, in document order.
    ///
    /// ⭐ This is the other half of [`Self::rects`], and the operator's
    /// *"the split panels have no mechanism to move them around"*: a tile
    /// knows where it is, and nothing until now knew where the *line between
    /// two tiles* was, so there was nothing to put a handle on.
    ///
    /// A boundary belongs to the `Split` that owns the two children it
    /// separates, which is why it carries a [`Boundary::path`] rather than a
    /// slot index. **Two slots that touch on screen do not necessarily share a
    /// parent** — in `MainLeft` the main tile touches every side tile, and
    /// dragging the line between them has to move the *root* split's weight,
    /// not the side column's. A per-slot handle could not express that; a
    /// per-split one is exactly right by construction.
    pub fn boundaries(&self) -> Vec<Boundary> {
        let mut out = Vec::new();
        self.walk_boundaries(TileRect::FULL, &mut Vec::new(), &mut out);
        out
    }

    fn walk_boundaries(&self, area: TileRect, path: &mut Vec<usize>, out: &mut Vec<Boundary>) {
        let Parcel::Split { presentation, weights, children } = self else { return };
        if children.is_empty() {
            return;
        }
        // The same normalization [`Self::place`] renders with, so a handle can
        // never sit somewhere the tiles do not actually meet.
        let w = safe_weights(weights, children.len());
        let total: f64 = w.iter().sum();
        let mut cum = 0.0f64;
        for (i, child) in children.iter().enumerate() {
            let lo = cum / total;
            cum += w[i];
            let hi = if i + 1 == children.len() { 1.0 } else { cum / total };
            if i + 1 < children.len() {
                out.push(Boundary {
                    path: path.clone(),
                    edge: i,
                    presentation: *presentation,
                    area,
                    pos: hi,
                });
            }
            let sub = match presentation {
                Presentation::Row => TileRect {
                    x: area.x + lo * area.w,
                    y: area.y,
                    w: (hi - lo) * area.w,
                    h: area.h,
                },
                Presentation::Column => TileRect {
                    x: area.x,
                    y: area.y + lo * area.h,
                    w: area.w,
                    h: (hi - lo) * area.h,
                },
            };
            path.push(i);
            child.walk_boundaries(sub, path, out);
            path.pop();
        }
    }

    /// Move one boundary. `pos` is where it should sit **inside its own split's
    /// area**, as a fraction along that split's axis — which is exactly what
    /// [`Boundary::pos`] reports, so a drag is *read the boundary, offer a new
    /// `pos`*.
    ///
    /// ⭐ **Only the two children either side of the line move.** Everything
    /// else in the parcel, at every level, is untouched to the bit — the same
    /// rule [`Self::split_slot`] follows and for the same reason: you grabbed
    /// one line, so one line moves. Their combined weight is conserved, so the
    /// split's other children do not change size at all.
    ///
    /// Returns `true` if the weights actually changed. ⚠ **A clamped drag that
    /// lands where the boundary already was returns `false`**, because the
    /// caller uses this answer to decide whether the operator has *authored*
    /// the desk ([`crate::shell::windowing::desk::Desk::resize`]) — and a press with no movement,
    /// or a drag held against the minimum, must not silently take the layout
    /// out of the generator's hands.
    pub fn resize(&mut self, path: &[usize], edge: usize, pos: f64) -> bool {
        if !pos.is_finite() {
            return false;
        }
        let Some(Parcel::Split { weights, children, .. }) = self.node_mut(path) else {
            return false;
        };
        // ⚠ Repair the whole vector, not just a wrong length — and this is
        // stricter than [`Self::insert_beside`]'s repair on purpose.
        // [`Self::boundaries`] reports a line's position through
        // [`safe_weights`], which is also what [`Self::rects`] draws with, so a
        // hostile vector puts the handle where the tiles *appear* to meet while
        // leaving `resize` to do arithmetic on the raw numbers — a drag that
        // jumps somewhere the operator did not point. Normalizing to the same
        // values the screen is showing makes the handle and the tiles agree by
        // construction, which is the whole reason `safe_weights` exists.
        if !(weights.len() == children.len()
            && weights.iter().all(|w| w.is_finite() && *w > 0.0))
        {
            *weights = vec![1.0; children.len()];
        }
        if edge + 1 >= children.len() {
            return false;
        }
        let total: f64 = weights.iter().sum();
        if !total.is_finite() || total <= 0.0 {
            return false;
        }
        let before: f64 = weights[..edge].iter().sum();
        let pair = weights[edge] + weights[edge + 1];
        // A floor on each side, so a drag cannot annihilate a tile and leave a
        // window with a 0-pixel box — the invisible-window failure this repo
        // already paid for once (`safe_weights`, and rule 0 before it).
        // ⚠ This is NOT B-38's minimum tile *size*: that one is in surface
        // pixels and refuses a SPLIT. This is a share of one split's own area
        // and only clamps a drag.
        let floor = (MIN_SHARE * total).min(pair / 2.0);
        let want = (pos * total - before).clamp(floor, pair - floor);
        if want == weights[edge] {
            return false;
        }
        weights[edge] = want;
        weights[edge + 1] = pair - want;
        true
    }

    /// The node a [`Boundary::path`] names, if the path still leads to one.
    ///
    /// `None` rather than a clamp or a panic: a path is captured when a handle
    /// is built and spent when it is dragged, and the parcel can be split,
    /// reset or regenerated in between. A stale path must act on **nothing**,
    /// never on whatever node now happens to be at those indices.
    fn node_mut(&mut self, path: &[usize]) -> Option<&mut Parcel> {
        let mut node = self;
        for i in path {
            let Parcel::Split { children, .. } = node else { return None };
            node = children.get_mut(*i)?;
        }
        Some(node)
    }

    fn place(&self, area: TileRect, out: &mut Vec<TileRect>) {
        match self {
            Parcel::Slot => out.push(area),
            Parcel::Split { presentation, weights, children } => {
                if children.is_empty() {
                    return;
                }
                let w = safe_weights(weights, children.len());
                let total: f64 = w.iter().sum();
                let mut cum = 0.0f64;
                for (i, child) in children.iter().enumerate() {
                    let lo = cum / total;
                    cum += w[i];
                    // The far edge is pinned, not computed: see the note above.
                    let hi = if i + 1 == children.len() { 1.0 } else { cum / total };
                    let sub = match presentation {
                        Presentation::Row => TileRect {
                            x: area.x + lo * area.w,
                            y: area.y,
                            w: (hi - lo) * area.w,
                            h: area.h,
                        },
                        Presentation::Column => TileRect {
                            x: area.x,
                            y: area.y + lo * area.h,
                            w: area.w,
                            h: (hi - lo) * area.h,
                        },
                    };
                    child.place(sub, out);
                }
            }
        }
    }
}

/// Weights made safe to divide an area by: `len` positive, finite numbers.
///
/// ⚠ **This is [`crate::shell::windowing::tiling`]'s `main_fraction` lesson generalized, not a
/// defensive clamp.** `f64::clamp` returns the `NaN` it was given, and a `NaN`
/// reaching `style.setProperty` as `calc(NaN%)` makes the browser discard the
/// declaration **silently** — the window is then present in the DOM, invisible
/// on screen, with nothing logged. That is the same failure shape as the 0×0 app
/// frame that `windowing_mode::resolve_focus`'s rule 0 was earned on.
///
/// A wrong *length* falls back the same way, because a parcel may be decoded
/// from an entity a different build wrote and the safe direction is a layout
/// that always works.
fn safe_weights(weights: &[f64], len: usize) -> Vec<f64> {
    let usable = weights.len() == len && weights.iter().all(|w| w.is_finite() && *w > 0.0);
    if usable {
        weights.to_vec()
    } else {
        vec![1.0; len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn deep_parcels() -> Vec<Parcel> {
        vec![
            Parcel::Slot,
            Parcel::even(Presentation::Row, 2),
            Parcel::even(Presentation::Column, 7),
            // Uneven, and the weights are not normalized — a drag will write
            // values like these.
            Parcel::split(
                Presentation::Row,
                vec![3.0, 1.0],
                vec![Parcel::Slot, Parcel::even(Presentation::Column, 3)],
            ),
            // Four levels, mixing axes at every one.
            Parcel::split(
                Presentation::Column,
                vec![2.0, 1.0, 1.0],
                vec![
                    Parcel::split(
                        Presentation::Row,
                        vec![1.0, 2.0],
                        vec![
                            Parcel::even(Presentation::Column, 2),
                            Parcel::split(
                                Presentation::Column,
                                vec![1.0, 3.0],
                                vec![Parcel::Slot, Parcel::even(Presentation::Row, 4)],
                            ),
                        ],
                    ),
                    Parcel::even(Presentation::Row, 5),
                    Parcel::Slot,
                ],
            ),
        ]
    }

    fn overlaps(a: TileRect, b: TileRect) -> bool {
        let x = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let y = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        x > 1e-9 && y > 1e-9
    }

    /// The one invariant every other gate in this module is a special case of:
    /// the slots **tile** the surface. A gap is a stripe of backdrop where a
    /// window should be; an overlap is a window nobody can click.
    ///
    /// Extracted so the mutation gates below can assert it after *every step*
    /// of a long edit sequence — which is the only way to catch a `split_slot`
    /// that is right on a two-slot row and wrong four levels down.
    fn assert_tiles_the_surface(p: &Parcel, what: &str) {
        let rects = p.rects();
        assert_eq!(rects.len(), p.slot_count(), "{what}: wrong number of rects for {p:?}");
        let area: f64 = rects.iter().map(|r| r.area()).sum();
        assert!((area - 1.0).abs() < 1e-9, "{what}: {p:?} covers {area} of the surface, not 1.0");
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.w > EPS && a.h > EPS && a.x >= -EPS && a.y >= -EPS
                    && a.x + a.w <= 1.0 + EPS && a.y + a.h <= 1.0 + EPS,
                "{what}: slot {i} of {p:?} is empty or off the surface: {a:?}"
            );
            for (j, b) in rects.iter().enumerate().skip(i + 1) {
                assert!(!overlaps(*a, *b), "{what}: slot {i} {a:?} overlaps slot {j} {b:?} in {p:?}");
            }
        }
    }

    /// ⭐ The invariant, over trees four levels deep and with unnormalized
    /// weights — strictly more than the four named arrangements can reach.
    #[test]
    fn the_slots_cover_the_surface_exactly_and_never_overlap() {
        for p in deep_parcels() {
            assert_tiles_the_surface(&p, "authored by hand");
        }
    }

    #[test]
    fn no_slot_leaves_the_surface_or_is_empty() {
        for p in deep_parcels() {
            for (i, r) in p.rects().iter().enumerate() {
                assert!(
                    r.x >= -EPS
                        && r.y >= -EPS
                        && r.x + r.w <= 1.0 + EPS
                        && r.y + r.h <= 1.0 + EPS
                        && r.w > EPS
                        && r.h > EPS,
                    "slot {i} of {p:?} is outside or empty: {r:?}"
                );
            }
        }
    }

    /// An undivided desk is one slot filling the surface — and that one slot is
    /// also the backdrop (`DESIGN-2026-10-26-b` §4.6).
    #[test]
    fn an_undivided_parcel_is_one_slot_filling_the_surface() {
        assert_eq!(Parcel::Slot.slot_count(), 1);
        assert_eq!(Parcel::Slot.rects(), vec![TileRect::FULL]);
        // …and `even` agrees, rather than wrapping it in a pointless split.
        assert_eq!(Parcel::even(Presentation::Row, 1), Parcel::Slot);
        assert_eq!(Parcel::even(Presentation::Column, 0), Parcel::Slot);
    }

    /// ⚠ Weights are a *proportion*, so scaling them all changes nothing. A drag
    /// that writes `[300, 100]` must lay out exactly like `[0.75, 0.25]`.
    #[test]
    fn only_the_ratio_of_the_weights_matters() {
        let a = Parcel::split(Presentation::Row, vec![3.0, 1.0], vec![Parcel::Slot, Parcel::Slot]);
        let b = Parcel::split(Presentation::Row, vec![300.0, 100.0], vec![Parcel::Slot, Parcel::Slot]);
        let c = Parcel::split(Presentation::Row, vec![0.75, 0.25], vec![Parcel::Slot, Parcel::Slot]);
        assert_eq!(a.rects(), b.rects());
        assert_eq!(a.rects(), c.rects());
        assert_eq!(a.rects()[0].w, 0.75);
    }

    #[test]
    fn a_row_runs_left_to_right_and_a_column_top_to_bottom() {
        let r = Parcel::even(Presentation::Row, 4).rects();
        assert!(r.windows(2).all(|w| w[0].x < w[1].x), "{r:?}");
        assert!(r.iter().all(|t| t.y == 0.0 && t.h == 1.0), "{r:?}");
        let c = Parcel::even(Presentation::Column, 4).rects();
        assert!(c.windows(2).all(|w| w[0].y < w[1].y), "{c:?}");
        assert!(c.iter().all(|t| t.x == 0.0 && t.w == 1.0), "{c:?}");
    }

    /// The far edge must land exactly on 1.0 at every nesting level — a
    /// sub-pixel shortfall is a visible hairline of backdrop down the last
    /// column, which is why the last edge is pinned rather than computed.
    #[test]
    fn the_last_slot_reaches_the_far_edge_exactly() {
        for n in 1..=16usize {
            let r = Parcel::even(Presentation::Row, n).rects();
            let last = r.last().unwrap();
            assert_eq!(last.x + last.w, 1.0, "{n} slots left a gap at the right edge");
            let c = Parcel::even(Presentation::Column, n).rects();
            let last = c.last().unwrap();
            assert_eq!(last.y + last.h, 1.0, "{n} slots left a gap at the bottom edge");
        }
        // And nested: the innermost right edge of a two-level row is still 1.0.
        let nested = Parcel::split(
            Presentation::Row,
            vec![1.0, 1.0],
            vec![Parcel::Slot, Parcel::even(Presentation::Column, 3)],
        );
        let r = nested.rects();
        assert_eq!(r.last().unwrap().x + r.last().unwrap().w, 1.0);
        assert_eq!(r.last().unwrap().y + r.last().unwrap().h, 1.0);
    }

    #[test]
    fn document_order_is_the_order_of_the_children() {
        // Row[ Slot, Column[Slot, Slot] ] ⇒ left tile first, then top-right,
        // then bottom-right. The caller zips this against its windows.
        let p = Parcel::split(
            Presentation::Row,
            vec![1.0, 1.0],
            vec![Parcel::Slot, Parcel::even(Presentation::Column, 2)],
        );
        let r = p.rects();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0], TileRect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 });
        assert_eq!(r[1], TileRect { x: 0.5, y: 0.0, w: 0.5, h: 0.5 });
        assert_eq!(r[2], TileRect { x: 0.5, y: 0.5, w: 0.5, h: 0.5 });
    }

    // -- the guard ----------------------------------------------------------

    /// ⭐ A `NaN` weight must not reach the stylesheet. `f64::clamp` would pass
    /// it straight through, and `calc(NaN%)` is discarded silently — a window
    /// with no geometry at all, invisible with nothing logged.
    #[test]
    fn a_hostile_weight_falls_back_to_an_even_division() {
        let even = Parcel::even(Presentation::Row, 2).rects();
        for junk in [
            vec![f64::NAN, 1.0],
            vec![f64::INFINITY, 1.0],
            vec![0.0, 1.0],
            vec![-1.0, 1.0],
            vec![1.0],           // too few
            vec![1.0, 1.0, 1.0], // too many
            vec![],
        ] {
            let p = Parcel::split(Presentation::Row, junk.clone(), vec![Parcel::Slot, Parcel::Slot]);
            let r = p.rects();
            assert_eq!(r, even, "weights {junk:?} did not fall back to an even split");
            for t in &r {
                assert!(t.x.is_finite() && t.y.is_finite() && t.w.is_finite() && t.h.is_finite());
            }
        }
    }

    /// A split with no children is not something this module can build, but it
    /// could be decoded from an entity another build wrote. It must contribute
    /// nothing, not panic and not divide by zero.
    #[test]
    fn a_childless_split_contributes_nothing() {
        let p = Parcel::split(Presentation::Row, vec![], vec![]);
        assert_eq!(p.slot_count(), 0);
        assert!(p.rects().is_empty());
        // …and it does not poison a parcel it is nested in.
        let outer = Parcel::split(
            Presentation::Row,
            vec![1.0, 1.0],
            vec![Parcel::Slot, Parcel::split(Presentation::Row, vec![], vec![])],
        );
        assert_eq!(outer.rects(), vec![TileRect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 }]);
    }

    #[test]
    fn a_layout_is_a_pure_function_of_the_parcel() {
        for p in deep_parcels() {
            assert_eq!(p.rects(), p.rects(), "{p:?} drifted between two calls");
        }
    }

    // -- the mutation verbs (`DESIGN-2026-10-26-b` §5.3) --------------------

    /// How deep the tree is, for the gates that care that a split did NOT add
    /// a level.
    fn depth(p: &Parcel) -> usize {
        match p {
            Parcel::Slot => 0,
            Parcel::Split { children, .. } => {
                1 + children.iter().map(depth).max().unwrap_or(0)
            }
        }
    }

    /// The operator's first-ever split: an undivided desk becomes two slots,
    /// and the new one is on the side the arrow pointed at.
    #[test]
    fn splitting_an_undivided_parcel_divides_the_surface_in_two() {
        for (dir, new_index, new_rect) in [
            (Dir::Right, 1, TileRect { x: 0.5, y: 0.0, w: 0.5, h: 1.0 }),
            (Dir::Left, 0, TileRect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 }),
            (Dir::Down, 1, TileRect { x: 0.0, y: 0.5, w: 1.0, h: 0.5 }),
            (Dir::Up, 0, TileRect { x: 0.0, y: 0.0, w: 1.0, h: 0.5 }),
        ] {
            let mut p = Parcel::Slot;
            assert_eq!(p.split_slot(0, dir), Some(new_index), "{dir:?}");
            assert_eq!(p.slot_count(), 2, "{dir:?}");
            assert_eq!(p.rects()[new_index], new_rect, "{dir:?} put the new slot in the wrong place");
            assert_tiles_the_surface(&p, "after the first split");
        }
    }

    /// ⭐⭐ `DESIGN-2026-10-26-b` §2.2, as a gate. Adding a column beside a
    /// column must produce a row of three at ONE level — not a binary cascade.
    /// i3's migration note says this is the decision that is painful to
    /// revisit later, so it is pinned now.
    #[test]
    fn a_split_along_the_parents_axis_adds_a_sibling_and_not_a_level() {
        let mut p = Parcel::even(Presentation::Row, 2);
        assert_eq!(depth(&p), 1);
        assert_eq!(p.split_slot(0, Dir::Right), Some(1));
        assert_eq!(p.slot_count(), 3);
        assert_eq!(depth(&p), 1, "the split nested instead of adding a sibling: {p:?}");
        match &p {
            Parcel::Split { presentation, children, .. } => {
                assert_eq!(*presentation, Presentation::Row);
                assert_eq!(children.len(), 3);
                assert!(children.iter().all(|c| matches!(c, Parcel::Slot)), "{children:?}");
            }
            other => panic!("expected a row of three slots, got {other:?}"),
        }
    }

    /// …and across that axis it has to nest, because a row cannot hold a
    /// top-and-bottom pair without a child.
    #[test]
    fn a_split_across_the_parents_axis_nests() {
        let mut p = Parcel::even(Presentation::Row, 2);
        assert_eq!(p.split_slot(0, Dir::Down), Some(1));
        assert_eq!(p.slot_count(), 3);
        assert_eq!(depth(&p), 2, "{p:?}");
        match &p {
            Parcel::Split { children, .. } => match &children[0] {
                Parcel::Split { presentation, children, .. } => {
                    assert_eq!(*presentation, Presentation::Column);
                    assert_eq!(children.len(), 2);
                }
                other => panic!("expected the left slot to become a column, got {other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    /// ⭐ **The division is LOCAL.** You pointed at one tile, so one tile
    /// becomes two and every other tile stays exactly where it was — which is
    /// the property that makes the surface teach itself.
    #[test]
    fn only_the_slot_you_split_changes_size() {
        let before = Parcel::even(Presentation::Row, 4).rects();
        let mut p = Parcel::even(Presentation::Row, 4);
        assert_eq!(p.split_slot(1, Dir::Right), Some(2));
        let after = p.rects();
        assert_eq!(after.len(), 5);
        // The untouched neighbours, by identity — not by "close enough".
        assert_eq!(after[0], before[0], "the slot before the split moved");
        assert_eq!(after[3], before[2], "a slot after the split moved");
        assert_eq!(after[4], before[3], "a slot after the split moved");
        // And the two halves exactly fill what the target used to occupy.
        assert_eq!(after[1].x, before[1].x);
        assert_eq!(after[1].w + after[2].w, before[1].w);
        assert_eq!(after[2].x + after[2].w, before[1].x + before[1].w);
        assert_tiles_the_surface(&p, "after a local split");
    }

    /// ⚠ The returned index is a CONTRACT: [`crate::shell::windowing::desk::Desk::split`]
    /// inserts an empty occupant there, so an off-by-one here silently moves
    /// somebody else's window into the slot you just made.
    #[test]
    fn the_new_slot_index_brackets_the_target() {
        for (dir, want) in
            [(Dir::Left, 2), (Dir::Up, 2), (Dir::Right, 3), (Dir::Down, 3)]
        {
            let mut p = Parcel::even(Presentation::Row, 4);
            assert_eq!(p.split_slot(2, dir), Some(want), "{dir:?}");
        }
    }

    #[test]
    fn splitting_a_slot_that_is_not_there_changes_nothing() {
        for index in [1usize, 2, 99] {
            let mut p = Parcel::Slot;
            assert_eq!(p.split_slot(index, Dir::Right), None);
            assert_eq!(p, Parcel::Slot, "a failed split must not modify the parcel");
        }
        let mut p = Parcel::even(Presentation::Row, 3);
        let before = p.clone();
        assert_eq!(p.split_slot(3, Dir::Up), None);
        assert_eq!(p, before);
    }

    /// Structural equality, ignoring the weights — what "the shape came back"
    /// means for the gate below.
    fn same_shape(a: &Parcel, b: &Parcel) -> bool {
        match (a, b) {
            (Parcel::Slot, Parcel::Slot) => true,
            (
                Parcel::Split { presentation: pa, children: ca, .. },
                Parcel::Split { presentation: pb, children: cb, .. },
            ) => pa == pb && ca.len() == cb.len() && ca.iter().zip(cb).all(|(x, y)| same_shape(x, y)),
            _ => false,
        }
    }

    /// ⭐⭐ **Removing the slot you just made restores the SHAPE** — at every
    /// index, in every direction, over trees four levels deep.
    ///
    /// Shape and not bit-for-bit equality, and the distinction is documented on
    /// [`Parcel::remove_slot`]: a same-axis split renormalizes the row it was
    /// inserted into, because recovering which sibling it was split from would
    /// mean inferring provenance from a value (D25). Without the one-child
    /// collapse this fails on every nested case, leaving a node that looks
    /// identical on screen and compares unequal forever after.
    #[test]
    fn removing_the_slot_you_just_made_restores_the_shape() {
        for original in deep_parcels() {
            for index in 0..original.slot_count() {
                for dir in Dir::ALL {
                    let mut p = original.clone();
                    let new = p.split_slot(index, dir).expect("in-range split");
                    assert_eq!(p.slot_count(), original.slot_count() + 1);
                    assert_tiles_the_surface(&p, "mid-sequence");
                    assert!(p.remove_slot(new), "removing slot {new} failed");
                    assert!(
                        same_shape(&p, &original),
                        "split {index} {dir:?} then remove {new} left {p:?}, not {original:?}"
                    );
                }
            }
        }
    }

    /// …and a **nested** split round-trips exactly, weights included: the pair
    /// collapses back into the slot it replaced and the parent never learned
    /// anything happened.
    #[test]
    fn a_nested_split_round_trips_bit_for_bit() {
        for original in deep_parcels() {
            for index in 0..original.slot_count() {
                for dir in Dir::ALL {
                    let mut p = original.clone();
                    let new = p.split_slot(index, dir).expect("in-range split");
                    let nested = depth(&p) > depth(&original)
                        || original.slot_count() == 1;
                    assert!(p.remove_slot(new));
                    if nested {
                        assert_eq!(
                            p, original,
                            "a nested split {index} {dir:?} must undo exactly"
                        );
                    }
                }
            }
        }
    }

    /// ⭐ **The four directions are symmetric under removal**, so there is no
    /// asymmetry for the operator to trip over: splitting left and splitting
    /// right then undoing it land on the same surface, to the bit.
    #[test]
    fn the_directions_are_symmetric_under_removal() {
        for (a, b) in [(Dir::Left, Dir::Right), (Dir::Up, Dir::Down)] {
            for original in deep_parcels() {
                for index in 0..original.slot_count() {
                    let mut pa = original.clone();
                    let ia = pa.split_slot(index, a).unwrap();
                    assert!(pa.remove_slot(ia));
                    let mut pb = original.clone();
                    let ib = pb.split_slot(index, b).unwrap();
                    assert!(pb.remove_slot(ib));
                    assert_eq!(
                        pa.rects(),
                        pb.rects(),
                        "slot {index}: {a:?} and {b:?} disagree after being undone"
                    );
                }
            }
        }
    }

    /// A parcel always has at least one slot — there is no empty desk, and the
    /// backdrop IS that slot (`DESIGN-2026-10-26-b` §4.6).
    #[test]
    fn the_last_slot_cannot_be_removed() {
        let mut p = Parcel::Slot;
        assert!(!p.remove_slot(0));
        assert_eq!(p, Parcel::Slot);
        // …and the same once a split has collapsed back down to one.
        let mut p = Parcel::even(Presentation::Row, 2);
        assert!(p.remove_slot(1));
        assert_eq!(p, Parcel::Slot, "removing one of two slots must collapse to a bare slot");
        assert!(!p.remove_slot(0));
    }

    #[test]
    fn removing_a_slot_that_is_not_there_changes_nothing() {
        let mut p = Parcel::even(Presentation::Column, 3);
        let before = p.clone();
        assert!(!p.remove_slot(3));
        assert!(!p.remove_slot(99));
        assert_eq!(p, before);
    }

    /// The removed slot's area goes to a neighbour and the surface stays
    /// covered — at every index, in every one of the deep trees.
    #[test]
    fn removing_any_slot_leaves_the_surface_covered() {
        for original in deep_parcels() {
            for index in 0..original.slot_count() {
                let mut p = original.clone();
                if !p.remove_slot(index) {
                    assert_eq!(original.slot_count(), 1, "a removal failed on {original:?}");
                    continue;
                }
                assert_eq!(p.slot_count(), original.slot_count() - 1);
                assert_tiles_the_surface(&p, "after a removal");
            }
        }
    }

    /// ⭐ **The phase-change gate (F5).** Two-slot cases pass almost any
    /// implementation; the bugs live four levels down, in a tree a person built
    /// by clicking forty times. A fixed LCG so the sequence is identical on
    /// every run and in every engine — `Math.random` is unavailable to us by
    /// policy anyway, and a gate that fails one run in ten is not a gate.
    #[test]
    fn the_invariant_survives_forty_edits_in_a_row() {
        let mut p = Parcel::Slot;
        let mut seed = 0x2026_1026u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for step in 0..40 {
            let n = p.slot_count();
            let index = rnd() % n;
            // Remove about one edit in three, so the tree both grows and
            // shrinks and the collapse path is exercised in anger.
            if rnd() % 3 == 0 && n > 1 {
                assert!(p.remove_slot(index), "step {step}: remove {index} of {n}");
            } else {
                let dir = Dir::ALL[rnd() % 4];
                assert!(
                    p.split_slot(index, dir).is_some(),
                    "step {step}: split {index} of {n}"
                );
            }
            assert_tiles_the_surface(&p, &format!("step {step}"));
        }
        // It really did get deep and wide, or the gate proved nothing.
        assert!(p.slot_count() >= 8, "only reached {} slots: {p:?}", p.slot_count());
        assert!(depth(&p) >= 3, "only reached depth {}: {p:?}", depth(&p));
    }

    /// ⚠ A parcel decoded from an entity another build wrote can have a
    /// weights vector that does not match its children. `safe_weights` repairs
    /// that on the way to the screen; a MUTATION has to repair it on the way
    /// into the tree, or `weights.insert` panics in a click handler — and a
    /// panic in the frame loop takes the app down (D13).
    #[test]
    fn mutating_a_parcel_with_a_hostile_weights_vector_does_not_panic() {
        for junk in [vec![], vec![1.0], vec![1.0, 1.0, 1.0, 1.0], vec![f64::NAN, 1.0]] {
            for dir in Dir::ALL {
                let mut p = Parcel::split(
                    Presentation::Row,
                    junk.clone(),
                    vec![Parcel::Slot, Parcel::Slot],
                );
                assert!(p.split_slot(1, dir).is_some(), "{junk:?} {dir:?}");
                assert_tiles_the_surface(&p, "after splitting a hostile parcel");
            }
            let mut p =
                Parcel::split(Presentation::Row, junk.clone(), vec![Parcel::Slot, Parcel::Slot]);
            assert!(p.remove_slot(0));
            assert_tiles_the_surface(&p, "after removing from a hostile parcel");
        }
    }

    #[test]
    fn a_direction_names_an_axis_and_a_side() {
        assert_eq!(Dir::Right.axis(), (Presentation::Row, true));
        assert_eq!(Dir::Left.axis(), (Presentation::Row, false));
        assert_eq!(Dir::Down.axis(), (Presentation::Column, true));
        assert_eq!(Dir::Up.axis(), (Presentation::Column, false));
        let mut seen = std::collections::HashSet::new();
        for d in Dir::ALL {
            assert!(seen.insert(d.key()), "duplicate key {}", d.key());
            assert!(!d.glyph().is_empty());
            assert!(d.label_key().starts_with("parcel.split."));
        }
        assert_eq!(Dir::ALL.len(), 4);
    }

    /// ⭐⭐ **THE REGRESSION GATE.** A split button must not wear a glyph that
    /// already means something else inside a window.
    ///
    /// For one commit these were `← ↑ ↓ →`, and `←` is what the app player's
    /// back button wears (`"← Apps"`). That is a vocabulary collision on the
    /// surface — and, because **thirteen e2e sites find the back button as
    /// "the first button in this section whose text starts with `←`"** and the
    /// header comes first in DOM order, the strip hijacked every one of them.
    /// Two of those tests went red and passed at the parent commit.
    ///
    /// ⚠ This gate is cheap and narrow on purpose: it cannot know every glyph
    /// the app uses, so it pins the four that bit us and the rule that
    /// explains them — **no navigation arrows on a control that divides a
    /// slot.** A glyph that means *go somewhere* on a button that means *make
    /// a place* is wrong whatever the DOM says.
    #[test]
    fn no_split_glyph_is_a_navigation_arrow() {
        // The four that shipped and were withdrawn, plus the rest of the
        // family — any of them would read as "back" / "forward" in a header.
        const NAVIGATION: [&str; 12] = [
            "\u{2190}", "\u{2191}", "\u{2192}", "\u{2193}", // ← ↑ → ↓
            "\u{21e6}", "\u{21e7}", "\u{21e8}", "\u{21e9}", // ⇦ ⇧ ⇨ ⇩
            "\u{25c0}", "\u{25b6}", "\u{25b2}", "\u{25bc}", // ◀ ▶ ▲ ▼
        ];
        for d in Dir::ALL {
            let g = d.glyph();
            assert!(
                !NAVIGATION.contains(&g),
                "{d:?} wears {g:?}, a navigation arrow — in a window header that already \
                 means `back`, and thirteen e2e selectors find the back button by exactly \
                 that text. See `Dir::glyph`."
            );
        }
        // …and the four are distinct, or two sides are one button to the eye.
        let mut seen = std::collections::HashSet::new();
        for d in Dir::ALL {
            assert!(seen.insert(d.glyph()), "{d:?} shares a glyph with another direction");
        }
    }

    // -- boundaries and the drag (§5.4) ------------------------------------

    /// ⭐⭐ **The claim the whole resize feature rests on: a boundary is where
    /// two tiles actually MEET.** Checked against [`Parcel::rects`] rather than
    /// against the arithmetic that produced it, so a boundary list that agrees
    /// with a wrong layout cannot pass.
    ///
    /// For each boundary, the tile ending at the line and the tile starting at
    /// it must both exist in `rects()` with that exact coordinate.
    #[test]
    fn every_boundary_is_a_line_two_real_tiles_share() {
        for p in deep_parcels() {
            let rects = p.rects();
            let bounds = p.boundaries();
            // A split of `k` children owns `k-1` lines, and Σ(k-1) over the
            // tree is `slots - 1` for any shape — binary or not.
            assert_eq!(bounds.len(), p.slot_count() - 1, "{p:?}: boundary count");
            for b in &bounds {
                let line = b.line();
                let (before, after) = match b.presentation {
                    Presentation::Row => (line.x, line.x),
                    Presentation::Column => (line.y, line.y),
                };
                let ends = rects.iter().any(|r| match b.presentation {
                    Presentation::Row => (r.x + r.w - before).abs() < EPS,
                    Presentation::Column => (r.y + r.h - before).abs() < EPS,
                });
                let starts = rects.iter().any(|r| match b.presentation {
                    Presentation::Row => (r.x - after).abs() < EPS,
                    Presentation::Column => (r.y - after).abs() < EPS,
                });
                assert!(
                    ends && starts,
                    "{p:?}: boundary {} at {line:?} is not a line any two tiles share \
                     (ends={ends} starts={starts})",
                    b.key()
                );
                assert!(
                    b.pos > 0.0 && b.pos < 1.0,
                    "{p:?}: boundary {} sits at the edge of its own area ({})",
                    b.key(),
                    b.pos
                );
            }
        }
    }

    /// An undivided parcel has nothing to drag — and the handle layer must be
    /// empty rather than carry a line at the edge of the surface.
    #[test]
    fn an_undivided_parcel_has_no_boundaries() {
        assert!(Parcel::Slot.boundaries().is_empty());
        assert_eq!(Parcel::even(Presentation::Row, 2).boundaries().len(), 1);
        assert_eq!(Parcel::even(Presentation::Row, 5).boundaries().len(), 4);
    }

    /// ⭐ **`MainLeft`'s long edge belongs to the ROOT.** The main tile touches
    /// every side tile on screen, and the line between them must move the root
    /// split's weight — the specific case a per-*slot* handle could not express
    /// and the reason [`Boundary`] carries a path.
    #[test]
    fn the_boundary_between_the_main_tile_and_the_side_column_is_the_roots() {
        let p = crate::shell::windowing::tiling::parcel_for(
            crate::shell::windowing::tiling::TilePreset::MainLeft,
            4,
            crate::shell::windowing::tiling::MAIN_DEFAULT,
        );
        let bounds = p.boundaries();
        let root: Vec<&Boundary> = bounds.iter().filter(|b| b.path.is_empty()).collect();
        assert_eq!(root.len(), 1, "the root row divides main from the column once");
        assert_eq!(root[0].presentation, Presentation::Row);
        assert_eq!(root[0].area, TileRect::FULL, "the root's area is the surface");
        // …and the three lines inside the side column are the child's, with the
        // child's area — NOT the surface.
        let inner: Vec<&Boundary> = bounds.iter().filter(|b| !b.path.is_empty()).collect();
        assert_eq!(inner.len(), 2, "three side tiles, two lines between them");
        for b in inner {
            assert_eq!(b.presentation, Presentation::Column);
            assert!(b.area.w < 1.0, "a side line's area is the column, not the surface: {b:?}");
        }
    }

    /// ⭐ A drag moves **two** tiles and nothing else, at any depth.
    #[test]
    fn a_resize_moves_only_the_two_tiles_either_side_of_the_line() {
        for p in deep_parcels() {
            for b in p.boundaries() {
                let mut moved = p.clone();
                let target = (b.pos + 0.17).min(1.0 - MIN_SHARE);
                if !moved.resize(&b.path, b.edge, target) {
                    continue;
                }
                assert_tiles_the_surface(&moved, "after a resize");
                let before = p.rects();
                let after = moved.rects();
                assert_eq!(before.len(), after.len(), "a resize changed the slot count");
                let changed: Vec<usize> = (0..before.len())
                    .filter(|i| {
                        let (a, c) = (before[*i], after[*i]);
                        (a.x - c.x).abs() > EPS
                            || (a.y - c.y).abs() > EPS
                            || (a.w - c.w).abs() > EPS
                            || (a.h - c.h).abs() > EPS
                    })
                    .collect();
                // The two children either side of the line — each of which may
                // itself be a subtree of several slots — and nobody else.
                let (lo, hi) = {
                    let Parcel::Split { children, .. } = node_at(&p, &b.path) else {
                        panic!("the path does not lead to a split")
                    };
                    (children[b.edge].slot_count(), children[b.edge + 1].slot_count())
                };
                assert!(
                    changed.len() <= lo + hi,
                    "{p:?}: dragging {} moved {} tiles, but only {} are either side",
                    b.key(),
                    changed.len(),
                    lo + hi
                );
                assert!(!changed.is_empty(), "{p:?}: dragging {} moved nothing", b.key());
            }
        }
    }

    fn node_at<'a>(p: &'a Parcel, path: &[usize]) -> &'a Parcel {
        let mut node = p;
        for i in path {
            let Parcel::Split { children, .. } = node else { panic!("short path") };
            node = &children[*i];
        }
        node
    }

    /// ⭐ **The round trip: read the line, offer it back, and nothing moves.**
    /// This is what makes a drag that starts and does not move a no-op, which
    /// is what keeps a *click* on a divider from authoring the desk.
    #[test]
    fn offering_a_boundary_the_position_it_already_has_changes_nothing() {
        for p in deep_parcels() {
            for b in p.boundaries() {
                let mut same = p.clone();
                assert!(
                    !same.resize(&b.path, b.edge, b.pos),
                    "{p:?}: re-offering {}'s own position reported a change",
                    b.key()
                );
                assert_eq!(same, p, "{p:?}: a no-op resize of {} edited the tree", b.key());
            }
        }
    }

    /// ⚠ **A drag cannot annihilate a tile.** A window with a zero-pixel box is
    /// the invisible-window failure this repo has already paid for — so the
    /// clamp is a gate, not a nicety.
    #[test]
    fn a_drag_past_the_end_leaves_both_tiles_visible() {
        for p in deep_parcels() {
            for b in p.boundaries() {
                for target in [-5.0, -0.001, 0.0, 1.0, 1.0001, 90.0] {
                    let mut dragged = p.clone();
                    dragged.resize(&b.path, b.edge, target);
                    assert_tiles_the_surface(&dragged, &format!("dragged to {target}"));
                    let Parcel::Split { weights, .. } = node_at(&dragged, &b.path) else {
                        panic!("the path stopped leading to a split")
                    };
                    let total: f64 = weights.iter().sum();
                    for (i, w) in weights.iter().enumerate() {
                        assert!(
                            w / total >= MIN_SHARE - EPS,
                            "dragging {} to {target} left child {i} at {:.6} of its parent",
                            b.key(),
                            w / total
                        );
                    }
                }
            }
        }
    }

    /// The siblings that are not either side of the line keep their size
    /// **exactly** — the pair's combined weight is conserved.
    #[test]
    fn a_resize_conserves_the_pairs_weight_so_other_siblings_do_not_move() {
        let mut p = Parcel::split(
            Presentation::Row,
            vec![1.0, 1.0, 1.0, 1.0],
            vec![Parcel::Slot, Parcel::Slot, Parcel::Slot, Parcel::Slot],
        );
        let before = p.rects();
        assert!(p.resize(&[], 1, 0.4));
        let after = p.rects();
        assert_eq!(before[0], after[0], "column 1 moved");
        assert_eq!(before[3], after[3], "column 4 moved");
        assert!((after[1].w - 0.15).abs() < EPS, "{:?}", after[1]);
        assert!((after[2].w - 0.35).abs() < EPS, "{:?}", after[2]);
    }

    /// ⚠ A path captured before an edit and spent after it must act on
    /// **nothing**. A stale handle that resizes whatever is now at those
    /// indices is a control that moves a boundary the operator cannot see.
    #[test]
    fn a_stale_or_impossible_path_is_refused() {
        let mut p = Parcel::even(Presentation::Row, 3);
        assert!(!p.resize(&[0], 0, 0.5), "a Slot is not a split");
        assert!(!p.resize(&[9], 0, 0.5), "there is no tenth child");
        assert!(!p.resize(&[], 2, 0.5), "there is no line after the last child");
        assert!(!p.resize(&[], 7, 0.5));
        assert!(!p.resize(&[], 0, f64::NAN), "NaN must never reach a weight");
        assert!(!p.resize(&[], 0, f64::INFINITY));
        assert_eq!(p, Parcel::even(Presentation::Row, 3), "a refused resize edited the tree");
    }

    /// ⭐ **A drag and the tiles it is dragging must agree about where the line
    /// IS, even on a parcel nobody should have written.** `boundaries()` and
    /// `rects()` both go through `safe_weights`; `resize` repairs the vector to
    /// the same values, so a handle on a hostile parcel moves the line it is
    /// drawn on rather than jumping. The claim: after one resize, the boundary
    /// reports the position that was asked for.
    #[test]
    fn a_drag_on_a_hostile_parcel_moves_the_line_it_is_drawn_on() {
        for bad in [vec![], vec![1.0], vec![f64::NAN, 1.0], vec![0.0, 0.0], vec![-1.0, 2.0]] {
            let mut p = Parcel::Split {
                presentation: Presentation::Row,
                weights: bad.clone(),
                children: vec![Parcel::Slot, Parcel::Slot, Parcel::Slot],
            };
            let b = p.boundaries()[0].clone();
            assert!(p.resize(&b.path, b.edge, 0.2), "{bad:?}: the drag was refused");
            let after = p.boundaries()[0].clone();
            assert!(
                (after.pos - 0.2).abs() < EPS,
                "{bad:?}: asked for 0.2, the line reports {}",
                after.pos
            );
            assert_tiles_the_surface(&p, &format!("hostile {bad:?} after a drag"));
        }
    }

    /// A hostile weights vector is repaired on the way in, here as everywhere
    /// else in this module — a parcel can be decoded from an entity another
    /// build wrote.
    #[test]
    fn resizing_a_parcel_with_a_hostile_weights_vector_does_not_panic() {
        for bad in [vec![], vec![1.0], vec![f64::NAN, 1.0], vec![0.0, 0.0], vec![-1.0, 2.0]] {
            let mut p = Parcel::Split {
                presentation: Presentation::Row,
                weights: bad.clone(),
                children: vec![Parcel::Slot, Parcel::Slot, Parcel::Slot],
            };
            p.resize(&[], 0, 0.3);
            p.resize(&[], 1, 0.8);
            assert_tiles_the_surface(&p, &format!("after resizing {bad:?}"));
            // And the boundary list of a hostile parcel is still honest.
            for b in p.boundaries() {
                assert!(b.pos.is_finite() && b.pos > 0.0 && b.pos < 1.0, "{b:?}");
            }
        }
    }

    /// ⭐ **A boundary's key does not move when the boundary does.** The
    /// renderer keeps one element alive across a drag by comparing these, so a
    /// key that changed with the position would destroy the element under the
    /// pointer on the first pointer move.
    #[test]
    fn a_boundarys_key_survives_its_own_drag() {
        let mut p = crate::shell::windowing::tiling::parcel_for(
            crate::shell::windowing::tiling::TilePreset::Grid,
            6,
            crate::shell::windowing::tiling::MAIN_DEFAULT,
        );
        let before: Vec<String> = p.boundaries().iter().map(Boundary::key).collect();
        let b = p.boundaries()[1].clone();
        assert!(p.resize(&b.path, b.edge, b.pos + 0.2));
        let after: Vec<String> = p.boundaries().iter().map(Boundary::key).collect();
        assert_eq!(before, after, "a drag renamed the boundaries");
        // …and a SPLIT does change them, which is the other half of the
        // contract: the handle layer has to be rebuilt then.
        p.split_slot(0, Dir::Down);
        assert_ne!(
            before,
            p.boundaries().iter().map(Boundary::key).collect::<Vec<_>>(),
            "a split left the boundary keys unchanged, so new lines get no handle"
        );
    }

    /// ⛔ The operator's 12-21 sighting: tiles switched from columns to rows kept the column
    /// handles. The keys of three columns and three rows are the same, so it is
    /// [`Boundary::same_handle`] that must tell them apart, and a drag must not.
    #[test]
    fn columns_turned_to_rows_are_not_the_same_handles() {
        let cols = Parcel::even(Presentation::Column, 3).boundaries();
        let rows = Parcel::even(Presentation::Row, 3).boundaries();
        assert_eq!(
            cols.iter().map(Boundary::key).collect::<Vec<_>>(),
            rows.iter().map(Boundary::key).collect::<Vec<_>>(),
            "the premise: the keys alone cannot tell the two apart"
        );
        assert!(cols.iter().zip(&rows).all(|(c, r)| !c.same_handle(r)), "a column handle stood for a row line");
        let mut p = Parcel::even(Presentation::Row, 3);
        let before = p.boundaries();
        assert!(p.resize(&before[0].path, before[0].edge, before[0].pos + 0.1));
        assert!(
            before.iter().zip(&p.boundaries()).all(|(a, b)| a.same_handle(b)),
            "a drag stopped a handle standing for its own line"
        );
    }

    /// The surface→parent conversion a renderer does, checked both ways round.
    #[test]
    fn a_pointer_position_on_the_surface_maps_into_the_parents_fraction() {
        let p = Parcel::split(
            Presentation::Row,
            vec![1.0, 1.0],
            vec![Parcel::Slot, Parcel::even(Presentation::Column, 2)],
        );
        let bounds = p.boundaries();
        let root = bounds.iter().find(|b| b.path.is_empty()).unwrap();
        // The root spans the surface, so the two are the same number.
        assert_eq!(root.pos_from_surface(0.5), Some(0.5));
        let inner = bounds.iter().find(|b| !b.path.is_empty()).unwrap();
        // The nested column occupies the bottom-right quadrant's full height,
        // so a pointer a quarter down the SURFACE is a quarter down it too…
        assert_eq!(inner.area.h, 1.0);
        assert_eq!(inner.pos_from_surface(0.25), Some(0.25));
        // …and a degenerate area yields nothing rather than an infinity.
        let flat = Boundary { area: TileRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, ..inner.clone() };
        assert_eq!(flat.pos_from_surface(0.5), None);
        assert_eq!(root.pos_from_surface(f64::NAN), None);
    }

    /// The long sequence again, with the drag in the mix — the phase-change
    /// gate (F5) for this increment.
    #[test]
    fn the_invariant_survives_edits_and_drags_interleaved() {
        let mut p = Parcel::Slot;
        let mut seed = 0x1026_2027u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let mut deepest = 0usize;
        for step in 0..80 {
            let n = p.slot_count();
            deepest = deepest.max(n);
            match rnd() % 6 {
                0..=2 => {
                    p.split_slot(rnd() % n, Dir::ALL[rnd() % 4]);
                }
                3 => {
                    p.remove_slot(rnd() % n);
                }
                _ => {
                    let bounds = p.boundaries();
                    if !bounds.is_empty() {
                        let b = &bounds[rnd() % bounds.len()];
                        let pos = (rnd() % 1000) as f64 / 1000.0;
                        p.resize(&b.path, b.edge, pos);
                    }
                }
            }
            assert_tiles_the_surface(&p, &format!("step {step}"));
            assert_eq!(p.boundaries().len(), p.slot_count() - 1, "step {step}: {p:?}");
        }
        assert!(deepest >= 5, "the sequence stayed trivial — reached {deepest} slots");
    }

    #[test]
    fn slot_count_counts_the_leaves_at_every_depth() {
        assert_eq!(Parcel::Slot.slot_count(), 1);
        assert_eq!(Parcel::even(Presentation::Row, 5).slot_count(), 5);
        let deep = &deep_parcels()[4];
        // Column[ Row[ Column[2], Column[Slot, Row[4]] ], Row[5], Slot ]
        assert_eq!(deep.slot_count(), 2 + 1 + 4 + 5 + 1);
    }
}
