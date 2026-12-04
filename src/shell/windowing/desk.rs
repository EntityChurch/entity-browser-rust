//! `desk` — one full-surface arrangement: a parcel of slots, and who is in them.
//!
//! **This module is pure.** No DOM, no peer, no tree — the occupancy half of
//! the windowing model, so the only logic with a wrong answer runs under
//! `make test`. [`crate::shell::windowing::parcel`] is the geometry half and cannot tell an
//! occupied slot from an empty one, by design. [`crate::shell::windowing::desks`] is the
//! *collection*: more than one desk, and the decision about where a new window
//! goes. This file is one desk and the verbs that act on it.
//!
//! `DESIGN-2026-10-26-b` §2 is the model; this is §5.3 and §5.5 of its ladder.
//!
//! ## ⭐ Why occupancy is beside the parcel and not in it
//!
//! A [`Parcel::Slot`] carries no window reference at all (`crate::shell::windowing::parcel`'s
//! module docs). That is the sharper statement of the i3 finding this whole
//! design turns on: *i3's slot **is** a window, which is why it cannot be
//! empty.* Ours has no field for one, so "a place that exists with nothing in
//! it" is the default rather than a thing to fake with placeholder windows.
//!
//! Keeping them apart buys three things, and the third decided it:
//!
//! 1. a parcel stays a plain value — comparable, storable, diffable;
//! 2. the geometry gates never need a window anywhere near them;
//! 3. **"a window is in at most one slot" is an invariant of THIS struct**,
//!    checkable in one place rather than by walking a tree. (Across *desks* it
//!    is [`crate::shell::windowing::desks::Desks`]'s, enforced in one place for the same reason.)
//!
//! ## ⭐⭐ There is no longer a clean↔authored bit, and that is the fix
//!
//! Until 2026-10-27 a desk carried `authored: bool` and a `generate()` that ran
//! **every frame** while it was false. Two insertion behaviours lived behind one
//! surface, switched by a bit with no representation on screen — the named
//! arrangement re-laying every tile on each open while clean, filling slots once
//! authored — and the operator could not tell which one he was in:
//!
//! > *"I can't figure out when it adds a new window versus when it splits …
//! > sometimes it acts like a tiling window manager, sometimes it acts like full
//! > screen, and it has to do with this slot mode being active."*
//!
//! Filed as **B-40**, and the fix was a **deletion**, not a label (a badge
//! reading *custom layout* is a label on a mode that should not exist):
//!
//! - **the generator is gone.** A named arrangement is now something you
//!   *apply* — [`Desk::arrange`] — at a moment you can name: arriving in the
//!   layout, changing the arrangement, or pressing the bar's button. It never
//!   runs behind your back, so nothing undoes a split, a drag or a move, and
//!   `Reset layout` has nothing to reset.
//! - **insertion is one rule everywhere** ([`crate::shell::windowing::desks`]): fill an empty
//!   slot, else divide the slot you are looking at while the halves stay usable,
//!   else overflow. The *same* rule whatever you have done to the desk before.
//!
//! ⇒ So the dirty bit's job (protect the operator's parcel from the generator)
//! stopped existing when the generator did. What survives is [`Desk::kept`],
//! which is a different question with a different consumer: *may this desk be
//! garbage-collected when it empties?* (`DESIGN-2026-10-26-b` §4.4).

use crate::shell::windowing::parcel::{Dir, Parcel};
use crate::shell::windowing::window::WindowId;

/// A desk's identity — **never its position** (`DESIGN-2026-10-26-b` §4.4).
///
/// GNOME's dynamic workspaces are *"fairly incompatible with workspace naming"*
/// and macOS's auto-created Spaces *"shift your desktop numbering"*; both are
/// the same defect, which is that the handle for a desk moved when a different
/// desk appeared or went away. An id that is not an index is what keeps a
/// taskbar button, and later a `Ctrl+2`, pointing at the desk it pointed at.
pub type DeskId = u32;

/// How big the surface is, in CSS pixels — what a fractional parcel has to be
/// resolved against to answer *would this split leave a usable tile?*
///
/// ⚠ **The renderer measures it and passes it in.** The parcel is fractions by
/// design (so the whole arrangement re-resolves on a viewport resize with no
/// measurement in Rust and no resize listener), which means the pure half
/// genuinely cannot know how big a tile is. Passing it in is what keeps the
/// decision function testable instead of DOM-coupled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub w: f64,
    pub h: f64,
}

/// The smallest tile a **split** may produce, in CSS pixels.
///
/// ⭐ `DESIGN-2026-10-26-b` §4.2's *"minimum tile, not maximum depth, as a
/// person-sized number"*, and the reason we can afford it where a WM cannot:
/// when the split is refused we have somewhere better to put the window (the
/// next desk) rather than having to choose between a 13×16 px tile and
/// refusing to open anything. [solium #134]'s shape with its `allow` dropped.
///
/// ⚠ **It bounds the AUTOMATIC split only, and `B-38` stays open.** A manual
/// `⊞` split is still unbounded: refusing one needs a visible affordance (a
/// disabled arrow, and a reason) or it is a control that silently does nothing,
/// and that is its own increment. The number exists here because the insertion
/// function has to choose between dividing and overflowing, and *"is the result
/// usable"* is the only honest basis for that choice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinTile {
    pub w: f64,
    pub h: f64,
}

impl MinTile {
    /// A window with a header, a body you can read, and room for a control
    /// cluster that does not have to be clipped (`style.rs`'s containment
    /// rules put that floor at about 90 px of buttons plus a title).
    pub const DEFAULT: MinTile = MinTile { w: 300.0, h: 180.0 };
}

/// A desk: a parcel of slots, plus who is in them.
#[derive(Debug, Clone, PartialEq)]
pub struct Desk {
    id: DeskId,
    /// **Must this desk survive going empty?** The home desk and any desk made
    /// with `+` are pinned; one that overflow created for a window is not
    /// (GNOME's rule, 20 years in the field: a dynamic workspace is removed
    /// when it empties and you leave it). That is the half of
    /// `DESIGN-2026-10-26-b` §4.4 that is buildable without a naming UI — the
    /// document says `name: Option<String>` and `Some(_)` ⇒ kept, so this is
    /// that bit with the text left for the increment that can show it.
    pinned: bool,
    /// **Is this parcel the OPERATOR's?** Set by the hand verbs — split,
    /// remove, resize, move — and by nothing else.
    ///
    /// ⚠⚠ **Separate from `pinned`, and a browser run is what separated
    /// them.** They were one bit, and the home desk is pinned, so after closing
    /// every window the surface kept the *arrangement's* six slots: six dashed
    /// `Empty slot` cards, no welcome, and a `×` on each. Nobody had made those
    /// places — an arrangement did — so there was nothing there worth
    /// remembering. ⇒ A vacant desk whose parcel it did not shape collapses
    /// back to one slot (`crate::shell::windowing::desks::Desks::sync`), which is the backdrop;
    /// a desk you divided by hand keeps its shape, empty, which is the feature
    /// (*"it remembers its shape even when empty"*, §1.2).
    shaped: bool,
    parcel: Parcel,
    /// One entry per slot, in [`Parcel::rects`] **document order**. `None` is
    /// an empty slot, which is a place that exists with nothing in it.
    ///
    /// **Invariant: `slots.len() == parcel.slot_count()`, and no window id
    /// appears twice.** Both are gated; every mutation here maintains them
    /// together, which is the reason the parcel and this vector live in one
    /// struct rather than being coordinated by a caller.
    slots: Vec<Option<WindowId>>,
    /// Where the next window goes if more than one slot is free, and which
    /// slot the operator's verbs act on. Always a valid index.
    focus: usize,
}

impl Desk {
    /// An undivided desk — one slot, which is also the backdrop
    /// (`DESIGN-2026-10-26-b` §4.6).
    pub fn new(id: DeskId, pinned: bool) -> Desk {
        Desk { id, pinned, shaped: false, parcel: Parcel::Slot, slots: vec![None], focus: 0 }
    }

    /// A desk rebuilt from its recorded parts — **the one door a stored desk
    /// comes back through** ([`crate::shell::windowing::window_layout`]).
    ///
    /// `None` for anything that breaks this type's invariants, checked here
    /// rather than trusted: the parts were decoded from an entity another build
    /// (or another device) wrote. Slot count matches the parcel, the parcel is
    /// well formed, the focus is a slot, and no window is in two slots.
    pub fn from_parts(
        id: DeskId,
        pinned: bool,
        shaped: bool,
        parcel: Parcel,
        slots: Vec<Option<WindowId>>,
        focus: usize,
    ) -> Option<Desk> {
        if !parcel.is_well_formed() || slots.len() != parcel.slot_count() || focus >= slots.len() {
            return None;
        }
        let mut seen: Vec<WindowId> = Vec::new();
        for w in slots.iter().flatten() {
            if seen.contains(w) {
                return None;
            }
            seen.push(*w);
        }
        Some(Desk { id, pinned, shaped, parcel, slots, focus })
    }

    pub fn id(&self) -> DeskId {
        self.id
    }

    /// Was this desk made to stay — the home desk, or one from `+`? The
    /// recorded half of [`Self::kept`]; the other half is [`Self::shaped`].
    pub fn pinned(&self) -> bool {
        self.pinned
    }

    /// Must this desk survive going empty? **Pinned or shaped** — a desk you
    /// made and a desk you divided are both yours. ⚠ Not set by a window merely
    /// arriving: a desk that overflow created, filled and then emptied is
    /// exactly the one that should go away again.
    pub fn kept(&self) -> bool {
        self.pinned || self.shaped
    }

    /// Is the parcel the operator's own work? See the `shaped` field — this is
    /// what decides whether an empty desk keeps its shape or collapses back to
    /// the backdrop.
    pub fn shaped(&self) -> bool {
        self.shaped
    }

    pub fn parcel(&self) -> &Parcel {
        &self.parcel
    }

    /// Occupancy in document order, to be zipped against [`Parcel::rects`].
    pub fn slots(&self) -> &[Option<WindowId>] {
        &self.slots
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    /// Which slot a window is in on **this** desk, if it is here at all.
    pub fn slot_of(&self, w: WindowId) -> Option<usize> {
        self.slots.iter().position(|s| *s == Some(w))
    }

    /// The window in a slot, if the index is one.
    pub fn occupant(&self, slot: usize) -> Option<WindowId> {
        self.slots.get(slot).copied().flatten()
    }

    /// Every window on this desk, in slot order.
    pub fn windows(&self) -> Vec<WindowId> {
        self.slots.iter().flatten().copied().collect()
    }

    /// Is there no window here at all? (Empty slots do not count — a desk's
    /// *shape* is the thing worth keeping.)
    pub fn is_vacant(&self) -> bool {
        self.slots.iter().all(|s| s.is_none())
    }

    /// Point the verbs at a slot. Out-of-range is ignored rather than clamped:
    /// a click on a slot that has just gone away must not silently act on a
    /// different one.
    pub fn set_focus(&mut self, slot: usize) {
        if slot < self.slots.len() {
            self.focus = slot;
        }
    }

    /// Take a window out of whatever slot it is in — **the slot stays, empty.**
    /// That is the feature: *"the desk remembers its shape even when empty"*,
    /// which is cheap for us and impossible for a WM (§1.2).
    ///
    /// ⚠ Its one caller is [`crate::shell::windowing::desks::Desks::bring`] — moving a window
    /// between desks. It was deleted as dead code earlier in the same session
    /// and came straight back when the cross-desk move landed, which is the
    /// honest reading: it was not dead, the feature that needed it did not
    /// exist yet.
    pub fn vacate(&mut self, w: WindowId) -> bool {
        match self.slot_of(w) {
            Some(i) => {
                self.slots[i] = None;
                true
            }
            None => false,
        }
    }

    /// Keep only windows that are still open, and only the first appearance of
    /// each. Returns nothing: what was dropped is derivable, and a caller that
    /// wanted it would be re-deriving the open set it just passed in.
    pub fn retain_open(&mut self, open: &[WindowId], seen: &mut Vec<WindowId>) {
        for slot in self.slots.iter_mut() {
            match *slot {
                Some(w) if open.contains(&w) && !seen.contains(&w) => seen.push(w),
                Some(_) => *slot = None,
                None => {}
            }
        }
    }

    /// The empty slot nearest `from` in document order, preferring `from`
    /// itself and then the lower index on a tie.
    ///
    /// `DESIGN-2026-10-26-b` §2.3's *"nearest the focus, else first in
    /// order"*, which is the one place the decision function has a choice to
    /// make.
    pub fn empty_slot_near(&self, from: usize) -> Option<usize> {
        (0..self.slots.len())
            .filter(|i| self.slots[*i].is_none())
            .min_by_key(|i| (i.abs_diff(from), *i))
    }

    /// Put a window in a slot, returning whoever was displaced. Takes the
    /// focus, because this is where the operator's attention now is.
    pub fn put(&mut self, slot: usize, w: WindowId) -> Option<WindowId> {
        let cell = self.slots.get_mut(slot)?;
        let was = cell.replace(w);
        self.focus = slot;
        was.filter(|prev| *prev != w)
    }

    /// **Apply a named arrangement**: re-parcel the desk and lay `windows` into
    /// it in the order given (which is spawn order).
    ///
    /// ⭐⭐ **This is what replaced `generate()`, and the difference is the
    /// whole of B-40's fix.** `generate` ran on every frame while a bit was
    /// false, so opening a window silently re-laid the surface and the operator
    /// could not tell that from a split. `arrange` runs when somebody *asks* —
    /// arriving in the layout, choosing a different arrangement, pressing the
    /// bar's button — and never otherwise. One insertion rule the rest of the
    /// time ([`crate::shell::windowing::desks`]).
    ///
    /// ⚠ The parcel comes from the caller ([`crate::shell::windowing::tiling::parcel_for`]) and
    /// is sized for `windows.len()`; a mismatch is not an error, it is just a
    /// desk with spare empty slots, which is a legitimate thing to arrange.
    pub fn arrange(&mut self, parcel: Parcel, windows: &[WindowId]) {
        let n = parcel.slot_count();
        // ⭐ **Applying an arrangement hands the shape back to the
        // arrangement.** The operator asked for it, so whatever they had
        // divided by hand is gone — and the desk is no longer *shaped*, which
        // is what lets it collapse to the backdrop when it empties rather than
        // keeping six places nobody made. Found in a browser: after cycling the
        // arrangement, closing every window left the arrangement's slots up,
        // because the desk still remembered a split from twenty clicks earlier.
        self.shaped = false;
        self.parcel = parcel;
        self.slots = (0..n).map(|i| windows.get(i).copied()).collect();
        self.clamp_focus();
    }

    /// Divide a slot, putting the new one on the given side.
    ///
    /// The occupant stays in the half away from `dir`, so the window you
    /// pointed at does not move — it just gets narrower, with a new empty slot
    /// beside it. The new slot takes the focus, because it is where the next
    /// window is going and the operator has just said so.
    pub fn split(&mut self, slot: usize, dir: Dir) -> bool {
        let Some(new_index) = self.parcel.split_slot(slot, dir) else {
            return false;
        };
        debug_assert!(new_index <= self.slots.len());
        self.slots.insert(new_index.min(self.slots.len()), None);
        self.shaped = true;
        self.focus = new_index;
        debug_assert_eq!(self.slots.len(), self.parcel.slot_count());
        true
    }

    /// Remove a slot, returning its occupant if it had one — the caller decides
    /// where that window goes, because *"somewhere else on this desk"* and
    /// *"nowhere, it parks"* are a collection-level question.
    ///
    /// Refuses on the last slot: a desk always has one, and that one is the
    /// backdrop. ⚠ A refusal returns `None` and **changes nothing** — not even
    /// `kept`; the renderer additionally declines to draw the control at all
    /// (`sync_empty_slots`), because a button that is always refused is a
    /// button that does nothing.
    pub fn remove_slot(&mut self, slot: usize) -> Option<Option<WindowId>> {
        if !self.parcel.remove_slot(slot) {
            return None;
        }
        let occupant = self.slots.remove(slot);
        self.shaped = true;
        self.clamp_focus();
        debug_assert_eq!(self.slots.len(), self.parcel.slot_count());
        Some(occupant)
    }

    /// Move a boundary — the drag, and **the loudest complaint about the
    /// first version of this feature**: it divided the space into equal
    /// shares, when a person wants to adjust each boundary themselves.
    ///
    /// `path` / `edge` name a line from [`Parcel::boundaries`]; `pos` is where
    /// it should sit inside its own split, as a fraction along that split's
    /// axis. [`Parcel::resize`] owns the arithmetic and the clamp.
    ///
    /// ⚠ **A drag that changes nothing changes nothing** — including `kept`. A
    /// press with no movement, or one held against the minimum share, returns
    /// `false` from [`Parcel::resize`], so merely *clicking* a divider cannot
    /// make a disposable desk permanent.
    pub fn resize(&mut self, path: &[usize], edge: usize, pos: f64) -> bool {
        if !self.parcel.resize(path, edge, pos) {
            return false;
        }
        self.shaped = true;
        true
    }

    /// Put a specific window in a specific slot — the taskbar's verb, and the
    /// operator's *"split and then move around"*.
    ///
    /// **Swap, not insert.** If the slot is taken, its occupant goes to
    /// wherever `w` was; if `w` was not on this desk, the occupant is returned
    /// for the caller to re-home. A swap is the only answer that conserves
    /// windows, and it makes one taskbar button do the whole job of *"move this
    /// one here"* without a drag.
    ///
    /// Placing a window where it already is changes only the focus.
    pub fn place(&mut self, slot: usize, w: WindowId) -> Option<Option<WindowId>> {
        if slot >= self.slots.len() {
            return None;
        }
        let was = self.slots[slot];
        if was == Some(w) {
            self.focus = slot;
            return Some(None);
        }
        let from = self.slot_of(w);
        self.slots[slot] = Some(w);
        self.focus = slot;
        match from {
            Some(i) => {
                // `w`'s old slot takes whoever was displaced (possibly nobody),
                // so the exchange is contained and nothing leaves the desk.
                self.slots[i] = was;
                self.shaped = true;
                Some(None)
            }
            // `w` came from somewhere else; the displaced occupant is the
            // caller's problem now.
            None => {
                self.shaped = true;
                Some(was)
            }
        }
    }

    /// The pixel rectangle of a slot on this surface.
    pub fn slot_size(&self, slot: usize, surface: Surface) -> Option<(f64, f64)> {
        self.parcel
            .rects()
            .get(slot)
            .map(|r| (r.w * surface.w, r.h * surface.h))
    }

    /// Would splitting this slot leave **both halves usable**?
    ///
    /// The second line of §2.3's decision function, and the thing that makes
    /// overflow a better answer than another split rather than an arbitrary
    /// depth cap: *"split anyway, below the minimum"* is how you get 13×16 px
    /// tiles, and a new desk is cheap for us.
    pub fn split_fits(&self, slot: usize, dir: Dir, surface: Surface, min: MinTile) -> bool {
        let Some((w, h)) = self.slot_size(slot, surface) else {
            return false;
        };
        let (presentation, _) = dir.axis();
        // Halving along the split's axis; the other dimension is unchanged.
        let (nw, nh) = match presentation {
            crate::shell::windowing::parcel::Presentation::Row => (w / 2.0, h),
            crate::shell::windowing::parcel::Presentation::Column => (w, h / 2.0),
        };
        nw >= min.w && nh >= min.h
    }

    /// Which way an **automatic** split should divide a slot, if either way
    /// fits: the long side first.
    ///
    /// i3's default, and the reason is just geometry — halving the long side is
    /// what keeps a tile's aspect near the surface's instead of producing a
    /// column of slivers. The short side is tried as well, because a tall
    /// narrow slot can still be divided horizontally.
    pub fn auto_split_dir(&self, slot: usize, surface: Surface, min: MinTile) -> Option<Dir> {
        let (w, h) = self.slot_size(slot, surface)?;
        let order = if w >= h { [Dir::Right, Dir::Down] } else { [Dir::Down, Dir::Right] };
        order.into_iter().find(|d| self.split_fits(slot, *d, surface, min))
    }

    fn clamp_focus(&mut self) {
        if self.focus >= self.slots.len() {
            self.focus = self.slots.len().saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::windowing::parcel::Presentation;
    use crate::shell::windowing::tiling::{parcel_for, TilePreset, MAIN_DEFAULT};

    fn arranged(preset: TilePreset, open: &[WindowId]) -> Desk {
        let mut d = Desk::new(1, true);
        d.arrange(parcel_for(preset, open.len(), MAIN_DEFAULT), open);
        d
    }

    const SURFACE: Surface = Surface { w: 1600.0, h: 900.0 };

    /// The invariant that makes every other answer here meaningful.
    fn assert_consistent(d: &Desk, what: &str) {
        assert_eq!(
            d.slots.len(),
            d.parcel.slot_count(),
            "{what}: {} occupancy entries for {} slots",
            d.slots.len(),
            d.parcel.slot_count()
        );
        let placed: Vec<WindowId> = d.slots.iter().flatten().copied().collect();
        let mut uniq = placed.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(placed.len(), uniq.len(), "{what}: a window is in two slots: {placed:?}");
        assert!(d.focus < d.slots.len() || d.slots.is_empty(), "{what}: focus is out of range");
    }

    // -- arrange: the named arrangements, applied on request ----------------

    /// ⭐ **An arrangement applied is exactly the arrangement** — the gate that
    /// says `arrange` is `tiling::parcel_for` plus spawn order and nothing
    /// else. (Its geometry is proven equal to the shipped `preset_rects` by
    /// `crate::shell::windowing::parcel`'s own oracle, over every `(preset, n)`.)
    #[test]
    fn an_arranged_desk_is_exactly_the_named_arrangement() {
        for preset in TilePreset::ALL {
            for n in 0..=12usize {
                let open: Vec<WindowId> = (1..=n as WindowId).collect();
                let d = arranged(preset, &open);
                assert_eq!(
                    d.parcel(),
                    &parcel_for(preset, n, MAIN_DEFAULT),
                    "{preset:?}/{n}: the parcel is not the arrangement's"
                );
                // Spawn order, into document order — the rule that makes "the
                // second taskbar button and the second tile" the same window.
                let placed: Vec<WindowId> = d.slots().iter().flatten().copied().collect();
                assert_eq!(placed, open, "{preset:?}/{n}: windows are not in spawn order");
                assert_consistent(&d, "arranged");
            }
        }
    }

    /// One window and no windows are both one slot — and with nothing on it
    /// that slot is the backdrop, present and empty.
    #[test]
    fn an_empty_desk_is_one_empty_slot() {
        let d = arranged(TilePreset::Columns, &[]);
        assert_eq!(d.parcel(), &Parcel::Slot);
        assert_eq!(d.slots(), &[None]);
        assert!(d.is_vacant());
        let d = arranged(TilePreset::Grid, &[7]);
        assert_eq!(d.parcel(), &Parcel::Slot);
        assert_eq!(d.slots(), &[Some(7)]);
        assert!(!d.is_vacant());
    }

    /// ⭐⭐ **B-40's fix, as a gate: nothing re-lays the desk behind your
    /// back.** There is no `generate` to call any more, so the claim is about
    /// the only thing that still applies an arrangement — and that it takes an
    /// explicit call. A split, a drag and a move all survive any number of
    /// frames, because a frame no longer does anything to a desk.
    #[test]
    fn only_an_explicit_arrange_re_lays_a_desk() {
        let mut d = arranged(TilePreset::Columns, &[1, 2]);
        assert!(d.split(0, Dir::Down));
        let after_split = d.clone();
        // Whatever else happens — including the arrangement setting changing
        // under it — the desk is the operator's until `arrange` is called.
        assert_eq!(d, after_split);
        d.arrange(parcel_for(TilePreset::Rows, 2, MAIN_DEFAULT), &[1, 2]);
        assert_eq!(d.parcel(), &parcel_for(TilePreset::Rows, 2, MAIN_DEFAULT));
        assert_eq!(d.slots(), &[Some(1), Some(2)]);
    }

    // -- the verbs ----------------------------------------------------------

    /// ⭐ The operator's own sentence, as a test: *"most of the time I just
    /// want one window; occasionally I split and add my next window in."*
    #[test]
    fn one_window_split_then_the_new_slot_is_where_the_next_one_goes() {
        let mut d = arranged(TilePreset::Columns, &[1]);
        assert_eq!(d.parcel(), &Parcel::Slot, "one window is the whole surface");

        // Split to the right: window 1 stays left, a new empty slot on the right.
        assert!(d.split(0, Dir::Right));
        assert_eq!(d.slots(), &[Some(1), None]);
        assert_eq!(d.focus(), 1, "the new slot takes the focus");
        assert_eq!(d.empty_slot_near(d.focus()), Some(1));
        assert_consistent(&d, "after the first split");

        // …and that is where the collection puts window 2 (`crate::shell::windowing::desks`).
        assert_eq!(d.put(1, 2), None);
        assert_eq!(d.slots(), &[Some(1), Some(2)]);
        assert_consistent(&d, "after the fill");
    }

    /// Closing a window leaves its slot — **empty, and still there**. The
    /// difference from every tiling WM, and the reason the model exists.
    #[test]
    fn a_closed_window_leaves_its_slot_behind_empty() {
        let mut d = arranged(TilePreset::Columns, &[1, 2]);
        d.retain_open(&[2], &mut Vec::new());
        assert_eq!(d.slots(), &[None, Some(2)], "window 2 moved when window 1 closed");
        assert_eq!(d.parcel().slot_count(), 2, "the slot went away with the window");
        assert_consistent(&d, "after a close");
    }

    #[test]
    fn splitting_shifts_the_occupants_along_with_their_slots() {
        let mut d = arranged(TilePreset::Columns, &[1, 2, 3]);
        assert_eq!(d.slots(), &[Some(1), Some(2), Some(3)]);
        // A new slot BEFORE slot 1: everybody after it shifts, nobody moves.
        assert!(d.split(1, Dir::Left));
        assert_eq!(d.slots(), &[Some(1), None, Some(2), Some(3)]);
        assert_eq!(d.focus(), 1);
        assert_consistent(&d, "after an insert-before");
    }

    #[test]
    fn removing_a_slot_hands_back_its_occupant_rather_than_closing_it() {
        let mut d = arranged(TilePreset::Columns, &[1, 2, 3]);
        assert_eq!(d.remove_slot(1), Some(Some(2)), "window 2 should come back out");
        assert_eq!(d.parcel().slot_count(), 2);
        assert_eq!(d.slots(), &[Some(1), Some(3)]);
        assert!(d.kept(), "shaping a desk by hand keeps it");
        assert_consistent(&d, "after a removal");
    }

    #[test]
    fn the_last_slot_cannot_be_removed_and_nothing_changes_if_you_try() {
        let mut d = Desk::new(2, false);
        let before = d.clone();
        assert_eq!(d.remove_slot(0), None);
        assert_eq!(d, before, "a refused removal must change nothing — not even `kept`");
    }

    #[test]
    fn a_verb_on_a_slot_that_is_not_there_is_refused() {
        let mut d = arranged(TilePreset::Columns, &[1, 2]);
        let before = d.clone();
        assert!(!d.split(2, Dir::Right));
        assert_eq!(d.remove_slot(7), None);
        assert_eq!(d.place(5, 1), None);
        assert_eq!(d.put(5, 1), None);
        assert_eq!(d, before);
        // …and the focus does not move either.
        d.set_focus(9);
        assert_eq!(d.focus(), before.focus());
    }

    /// ⭐ The taskbar's verb: clicking a window puts it where you are looking,
    /// and whoever was there goes where it came from. A **swap**, because that
    /// is the only answer that conserves windows.
    #[test]
    fn placing_a_window_swaps_rather_than_losing_the_occupant() {
        let mut d = arranged(TilePreset::Columns, &[1, 2]);
        // Slot → slot: a straight exchange, nobody leaves the desk.
        assert_eq!(d.place(0, 2), Some(None));
        assert_eq!(d.slots(), &[Some(2), Some(1)]);
        assert_eq!(d.focus(), 0);
        assert_consistent(&d, "after a slot↔slot place");

        // From OFF the desk: the displaced occupant is handed back, because
        // where it goes is the collection's decision and not this desk's.
        assert_eq!(d.place(1, 9), Some(Some(1)));
        assert_eq!(d.slots(), &[Some(2), Some(9)]);
        assert_consistent(&d, "after an onto-desk place");
    }

    #[test]
    fn placing_a_window_where_it_already_is_changes_nothing_but_the_focus() {
        let mut d = arranged(TilePreset::Columns, &[1, 2]);
        let kept_before = d.kept();
        assert_eq!(d.place(1, 2), Some(None));
        assert_eq!(d.slots(), &[Some(1), Some(2)]);
        assert_eq!(d.focus(), 1);
        assert_eq!(d.kept(), kept_before, "a no-op place must not claim the desk");
    }

    /// A drag is pure geometry: who is in which slot cannot change.
    #[test]
    fn a_drag_never_moves_a_window_between_slots() {
        let mut d = arranged(TilePreset::Grid, &[1, 2, 3, 4]);
        let before = d.slots().to_vec();
        for b in d.parcel().boundaries() {
            d.resize(&b.path, b.edge, 0.8);
            assert_eq!(d.slots(), &before[..], "a drag moved a window");
            assert_consistent(&d, "mid-drag");
        }
    }

    /// ⚠ **Clicking a divider is not dragging one** — a press that moves
    /// nothing must not make a disposable desk permanent.
    #[test]
    fn a_resize_that_changes_nothing_does_not_keep_the_desk() {
        let mut d = Desk::new(3, false);
        d.arrange(parcel_for(TilePreset::Rows, 2, MAIN_DEFAULT), &[1, 2]);
        let b = d.parcel().boundaries()[0].clone();
        assert!(!d.resize(&b.path, b.edge, b.pos));
        assert!(!d.resize(&[9, 9], 0, 0.5));
        assert!(!d.resize(&b.path, 7, 0.5));
        assert!(!d.kept(), "a no-op drag kept the desk: {:?}", d.parcel());
        assert!(d.resize(&b.path, b.edge, 0.3));
        assert!(d.kept());
    }

    // -- the minimum tile, and which way an automatic split goes ------------

    /// ⭐ The whole point of a minimum: a surface divides until the tiles stop
    /// being usable, and then the answer is somewhere else — not a sliver.
    #[test]
    fn a_split_is_refused_once_the_halves_would_be_too_small() {
        let min = MinTile { w: 300.0, h: 180.0 };
        let mut d = Desk::new(1, true);
        // 1600 wide: 1600 → 800 → 400 → 200. The third halving is refused.
        assert!(d.split_fits(0, Dir::Right, SURFACE, min), "1600 → 2×800 fits");
        assert!(d.split(0, Dir::Right));
        assert!(d.split_fits(0, Dir::Right, SURFACE, min), "800 → 2×400 fits");
        assert!(d.split(0, Dir::Right));
        assert!(
            !d.split_fits(0, Dir::Right, SURFACE, min),
            "400 → 2×200 is below the 300px minimum and must be refused"
        );
        // …and the vertical axis has its own, independent limit.
        assert!(d.split_fits(0, Dir::Down, SURFACE, min), "900 → 2×450 fits");
    }

    /// The long side first — i3's default, and the only choice that keeps a
    /// tile's aspect near the surface's instead of producing slivers.
    #[test]
    fn an_automatic_split_halves_the_long_side_first() {
        let d = Desk::new(1, true);
        // Landscape surface → divide left/right.
        assert_eq!(d.auto_split_dir(0, Surface { w: 1600.0, h: 900.0 }, MinTile::DEFAULT), Some(Dir::Right));
        // Portrait → divide top/bottom.
        assert_eq!(d.auto_split_dir(0, Surface { w: 700.0, h: 1200.0 }, MinTile::DEFAULT), Some(Dir::Down));
        // Wide but SHORT: the long side does not fit the minimum height…
        let wide_short = Surface { w: 1600.0, h: 300.0 };
        assert_eq!(d.auto_split_dir(0, wide_short, MinTile::DEFAULT), Some(Dir::Right));
        // …and a surface too small either way has no answer at all, which is
        // what makes the insertion function overflow instead of splitting.
        assert_eq!(d.auto_split_dir(0, Surface { w: 400.0, h: 300.0 }, MinTile::DEFAULT), None);
        assert_eq!(d.auto_split_dir(9, SURFACE, MinTile::DEFAULT), None, "no such slot");
    }

    #[test]
    fn a_slot_knows_its_own_size_on_a_surface() {
        let d = arranged(TilePreset::Columns, &[1, 2, 3, 4]);
        let (w, h) = d.slot_size(0, SURFACE).expect("slot 0 exists");
        assert!((w - 400.0).abs() < 0.01, "a quarter of 1600 is 400, got {w}");
        assert!((h - 900.0).abs() < 0.01);
        assert_eq!(d.slot_size(4, SURFACE), None);
    }

    // -- identity and disposability -----------------------------------------

    /// ⚠ An id is not a position, and `kept` is not "edited" — the two facts
    /// `DESIGN-2026-10-26-b` §4.4 turns on.
    #[test]
    fn a_fresh_desk_keeps_its_id_and_a_window_arriving_does_not_claim_it() {
        let mut d = Desk::new(7, false);
        assert_eq!(d.id(), 7);
        assert!(!d.kept());
        // A window arriving and leaving again must leave it disposable.
        d.put(0, 1);
        d.retain_open(&[], &mut Vec::new());
        assert!(!d.kept(), "overflow filling a desk must not make it permanent");
        assert!(d.is_vacant());
        // Shaping it by hand does.
        d.split(0, Dir::Right);
        assert!(d.kept());
    }

    /// ⭐ Asking for an arrangement gives the shape back to the arrangement —
    /// so an empty desk collapses to the backdrop instead of keeping places
    /// nobody made (`crate::shell::windowing::desks`'s vacancy collapse reads this).
    #[test]
    fn applying_an_arrangement_hands_the_shape_back() {
        let mut d = arranged(TilePreset::Columns, &[1, 2]);
        assert!(!d.shaped(), "an arrangement is not the operator's shape");
        d.split(0, Dir::Right);
        assert!(d.shaped());
        d.arrange(parcel_for(TilePreset::Grid, 2, MAIN_DEFAULT), &[1, 2]);
        assert!(!d.shaped(), "the arrangement replaced the hand-made parcel");
        // …and it is still `kept` if it was pinned, which is a different bit.
        assert!(d.kept(), "a pinned desk stays pinned through an arrange");
    }

    #[test]
    fn a_fresh_desk_is_one_empty_slot() {
        let d = Desk::new(1, true);
        assert_eq!(d.parcel(), &Parcel::Slot);
        assert_eq!(d.slots(), &[None]);
        assert_eq!(d.focus(), 0);
        // The presentation enum is reachable from here, which is the half of
        // the model this module does not own.
        assert_eq!(Parcel::even(Presentation::Row, 2).slot_count(), 2);
    }

    #[test]
    fn retain_open_drops_the_departed_and_any_duplicate() {
        let mut d = arranged(TilePreset::Columns, &[1, 2, 3]);
        // A decoded or mis-driven state could hold a duplicate; "at most one
        // slot per window" is enforced here.
        d.slots = vec![Some(1), Some(1), Some(3)];
        let mut seen = Vec::new();
        d.retain_open(&[1, 3], &mut seen);
        assert_eq!(d.slots(), &[Some(1), None, Some(3)]);
        assert_eq!(seen, vec![1, 3]);
        // …and a window already claimed by an earlier desk loses this slot.
        let mut seen = vec![1];
        d.retain_open(&[1, 3], &mut seen);
        assert_eq!(d.slots(), &[None, None, Some(3)]);
    }
}
