//! `desks` — more than one desk, and **the one decision about where a window
//! goes**.
//!
//! **This module is pure.** No DOM, no peer, no tree. [`crate::shell::windowing::desk`] is one
//! desk; this is the collection plus [`Desks::sync`], which is
//! `DESIGN-2026-10-26-b` §2.3's decision function and §5.5 of its ladder.
//!
//! ⇒ **The whole model written out for a reader, including the mode-transition
//! table and the known gaps:**
//! `docs/architecture/specs/REFERENCE-WINDOW-PLACEMENT.md`. This file is the
//! half of it that can be wrong in a way `make test` can see.
//!
//! ## ⭐⭐ One rule, and it is what deletes B-40
//!
//! ```text
//! a window opens ->
//!   1. an empty slot on this desk            -> occupy it (nearest the focus)
//!   2. the focused slot can be divided and
//!      both halves stay usable               -> divide it, occupy the new half
//!   3. otherwise, OVERFLOW:
//!        · desks allowed  -> a new desk, and the view FOLLOWS
//!        · desks not      -> take the focused slot; its occupant parks, visibly
//! ```
//!
//! **The same three lines whatever has been done to the desk before**, which is
//! the whole point. Until 2026-10-27 there were two insertion behaviours behind
//! one surface — a per-frame generator that re-laid every tile while a hidden
//! `authored` bit was false, and slot-filling once it flipped — and the operator
//! could not tell which he was in:
//!
//! > *"I can't figure out when it adds a new window versus when it splits …
//! > sometimes it acts like a tiling window manager, sometimes it acts like
//! > full screen, and it has to do with this slot mode being active."*
//!
//! ⇒ `B-40`, and the fix is the **removal** of the second behaviour rather than
//! a badge announcing which one is live. A named arrangement is now something
//! you *apply* at a moment you can name ([`crate::shell::windowing::desk::Desk::arrange`]), never
//! something that happens to the surface while you open a window.
//!
//! ## What each policy value buys, and why they are not hard-coded
//!
//! [`Insertion`] and [`crate::shell::windowing::windowing_mode::Overflow`] are the two values
//! §2.3's table varies, and together they are every row of it:
//!
//! | insertion | overflow | and you have |
//! |---|---|---|
//! | `FillSlots` | `Desk` | **one window per desk, a new desk each time** — the operator's *"new desks are one-to-one with windows"*, and `Solo` as the degenerate case |
//! | `AutoSplit` | `Park` | i3 with authored slots and a visible bench — today's `Tiled` |
//! | `AutoSplit` | `Desk` | i3 that overflows to another desk instead of to slivers |
//! | `FillSlots` | `Park` | *"slots you made, filled automatically"*, A2's gap |
//!
//! Nothing here reads a mode: the renderer resolves the mode into a [`Policy`]
//! and hands it in, so the table above is a test matrix rather than prose.
//!
//! ⚠ **`insertion` is NOT a field on a desk, and that is deliberate.**
//! `DESIGN-2026-10-26-b` §2.1 sketches one, but nothing on the surface sets it
//! per desk today — and a persisted field that only ever holds the value its
//! mode implies is a lie about where the decision lives. It arrives as a field
//! on the day there is a control for it.

use crate::shell::windowing::desk::{Desk, DeskId, MinTile, Surface};
use crate::shell::windowing::parcel::Parcel;
use crate::shell::windowing::tiling::{parcel_for, TilePreset};
use crate::shell::windowing::window::WindowId;
use crate::shell::windowing::windowing_mode::Overflow;

/// How a desk that has no empty slot makes room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insertion {
    /// Only an **empty slot** takes a window. A desk holds exactly as many
    /// windows as it has places, and everything else overflows.
    ///
    /// `DESIGN-2026-10-26-b` §4.1's default, for Stage Manager's reason: the
    /// passive thing has to be the default. An unparcelled desk has one slot,
    /// so this *is* one-window-one-desk with no configuration.
    FillSlots,
    /// Divide the slot you are looking at, while both halves stay usable
    /// ([`MinTile`]). i3's behaviour, with a floor and a better fallback.
    AutoSplit,
}

/// Everything [`Desks::sync`] needs that is not about windows: the two policy
/// values, how big the surface is, and the smallest tile worth making.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Policy {
    pub insertion: Insertion,
    pub overflow: Overflow,
    pub surface: Surface,
    pub min: MinTile,
}

/// Where a newly-opened window ended up.
///
/// ⚠ **Its consumer is the gates, and saying so is the point**: the renderer
/// reads the desks themselves, so this exists so a test can assert WHICH branch
/// of the decision function fired — *filled a slot* and *divided one* are
/// indistinguishable from the resulting geometry alone, and "the rule took the
/// branch I meant" is the claim worth gating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    /// It took an empty slot on the desk already in view.
    Slot(usize),
    /// The focused slot was divided and it took the new half.
    Divided(usize),
    /// A new desk was created for it, and the view moved there.
    NewDesk(DeskId),
    /// It took the focused slot and displaced the occupant, which parked. The
    /// last resort, and only when desks are not available.
    Displaced(WindowId),
}

/// Everything the *"should the named arrangement be applied to the desk in view
/// this frame?"* question turns on.
///
/// ⭐⭐ **It is a struct and a pure function because the decision used to be
/// three conditions inlined in `crate::shell::dom`, which `make test` cannot reach at
/// all** — the module is `#[cfg(target_arch = "wasm32")]`, so a rule living
/// there has no enforcement point but a browser. Two of the three conditions
/// below are corrections to behaviour the operator reported, and shipping a
/// correction with no gate is how it comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrangeAsk {
    /// First parcelled frame since the layout was last left. (The renderer
    /// spells this *`last_arranged` is `None`*.)
    pub arriving: bool,
    /// The stored arrangement is not the one that was applied last — Settings
    /// or the bar's button moved it.
    pub arrangement_changed: bool,
    /// How many windows [`Desks::fold_onto_the_home_desk`] just took off
    /// another desk. Non-zero means the parcel in view is being asked to hold
    /// windows it was not holding a frame ago.
    pub folded: usize,
    pub overflow: Overflow,
    /// Did the operator shape the parcel in view by hand
    /// ([`crate::shell::windowing::desk::Desk::shaped`])?
    pub shaped: bool,
}

/// Should the named arrangement be applied to the desk in view?
///
/// Three rules, and the order of the prose is the order of the reasoning:
///
/// 1. **the arrangement changed** → always. It is the one act that means
///    *re-lay this*, and it beats everything below, including a shaped parcel:
///    applying an arrangement is how you give a shape up.
/// 2. ⭐ **a parcel the operator SHAPED is never re-laid by a mode switch.**
///    Leaving a slot layout used to clear `last_arranged`, so a trip to the
///    column to read something and back replaced hand-made splits with the
///    stored arrangement. `REFERENCE-WINDOW-PLACEMENT.md` §4 already promised
///    the opposite — *"coming back puts you in front of the parcel you built"* —
///    so the code was the half that was wrong. Windows the shaped parcel has no
///    room for go to the bench or to a desk of their own, visibly.
/// 3. ⭐ **a mode with overflow DESKS does not arrange on arrival.** Arriving
///    with four windows open gets four desks, one each — *"desks would fill,
///    otherwise new windows go to new desks, and new desks are one-to-one with
///    windows"* — rather than all four tiled onto desk 1 by a stored preset
///    nobody asked for on the way in (*"then I went to desks, and then it went
///    to main window and a side column"*). [`Desks::sync`]'s step 3b places
///    them, so this is the deletion of a special case and not a new one.
///
/// ⚠ A bench mode **does** arrange on arrival, and also when a fold moved
/// something: it has nowhere to put the overflow but the bench, and arriving to
/// one window on screen and six named as *waiting* is the complaint this whole
/// arc started from.
pub fn should_arrange(ask: ArrangeAsk) -> bool {
    if ask.arrangement_changed {
        return true;
    }
    if ask.shaped {
        return false;
    }
    // A mode that can always make another desk never needs the surface re-laid
    // to fit what is open.
    if ask.overflow == Overflow::Desk {
        return false;
    }
    ask.arriving || ask.folded > 0
}

/// The desks, and which one you are looking at.
#[derive(Debug, Clone, PartialEq)]
pub struct Desks {
    /// Never empty. `desks[0]` is the home desk and is always `kept`.
    desks: Vec<Desk>,
    /// Always a valid index into `desks`.
    current: usize,
    next_id: DeskId,
}

impl Default for Desks {
    fn default() -> Self {
        Desks { desks: vec![Desk::new(1, true)], current: 0, next_id: 2 }
    }
}

impl Desks {
    pub fn new() -> Desks {
        Desks::default()
    }

    /// The desks rebuilt from a record — the door
    /// [`crate::shell::windowing::window_layout`] reads through.
    ///
    /// `None` unless this type's invariants hold: at least one desk, the first
    /// is the home desk and pinned, desk ids are unique and below `next_id` (so
    /// a new desk can never take a recorded one's id), `current` names one of
    /// them, and no window is on two desks.
    pub fn from_parts(desks: Vec<Desk>, current: DeskId, next_id: DeskId) -> Option<Desks> {
        if !desks.first().is_some_and(Desk::pinned) {
            return None;
        }
        let mut ids: Vec<DeskId> = Vec::new();
        let mut windows: Vec<WindowId> = Vec::new();
        for d in &desks {
            if ids.contains(&d.id()) || d.id() >= next_id {
                return None;
            }
            ids.push(d.id());
            for w in d.windows() {
                if windows.contains(&w) {
                    return None;
                }
                windows.push(w);
            }
        }
        let current = desks.iter().position(|d| d.id() == current)?;
        Some(Desks { desks, current, next_id })
    }

    /// Every desk in bar order. Read by the layout record; nothing on screen
    /// needs the desks themselves (see [`Self::roster`]).
    pub fn desks(&self) -> &[Desk] {
        &self.desks
    }

    /// The id the next desk will get. Recorded, so ids are never reused across
    /// a reload either.
    pub fn next_id(&self) -> DeskId {
        self.next_id
    }

    /// Take every window that is not in `open` out of its slot — **the slots
    /// stay**, as on a close. What a recorded layout goes through on the way
    /// in: a window that did not come back (restore refused it, its peer is not
    /// hosted here) leaves a place, not a hole in the record.
    pub fn keep_only(&mut self, open: &[WindowId]) {
        for d in self.desks.iter_mut() {
            for w in d.windows() {
                if !open.contains(&w) {
                    d.vacate(w);
                }
            }
        }
    }

    pub fn current(&self) -> &Desk {
        &self.desks[self.current]
    }

    pub fn current_mut(&mut self) -> &mut Desk {
        let i = self.current;
        &mut self.desks[i]
    }

    /// Every desk in bar order, as `(id, is_current, window_count)` — what a
    /// desk strip draws, without handing out the desks themselves.
    pub fn roster(&self) -> Vec<(DeskId, bool, usize)> {
        self.desks
            .iter()
            .enumerate()
            .map(|(i, d)| (d.id(), i == self.current, d.windows().len()))
            .collect()
    }

    /// Which desk a window is on, if any. `None` means **parked** — open, with
    /// no slot anywhere.
    pub fn desk_of(&self, w: WindowId) -> Option<DeskId> {
        self.desks.iter().find(|d| d.slot_of(w).is_some()).map(|d| d.id())
    }

    /// Open windows with **no slot on any desk**, in `open`'s own order.
    ///
    /// ⚠ `open`'s order is the PRESENTATION order the caller chose
    /// (`crate::shell::windowing::window_order`), not spawn order — the renderer applies the
    /// *New windows appear* preference once per frame and hands the result to
    /// every surface, this one included. So which benched window the automatic
    /// fill pulls in first follows the same preference the taskbar draws in.
    ///
    /// ⚠ **A parked window is `display: none`, not closed** — the element and
    /// its iframe document survive, which is the same mechanism (and the same
    /// caveat) as minimizing in `Layout::Solo`: a hidden element's timers and
    /// `rAF` are throttled, so a parked VM probably pauses. That measurement is
    /// still owed (`DESIGN-2026-10-26-b` §6), and **it applies to a window on
    /// another desk too** — which is the third way to be held-but-not-drawn and
    /// the reason the measurement matters more now, not less.
    pub fn parked(&self, open: &[WindowId]) -> Vec<WindowId> {
        open.iter().copied().filter(|w| self.desk_of(*w).is_none()).collect()
    }

    /// Switch desks by index. Out of range is refused rather than clamped.
    pub fn show(&mut self, index: usize) -> bool {
        if index >= self.desks.len() {
            return false;
        }
        self.current = index;
        true
    }

    /// Switch to the desk with this id.
    pub fn show_id(&mut self, id: DeskId) -> bool {
        match self.desks.iter().position(|d| d.id() == id) {
            Some(i) => self.show(i),
            None => false,
        }
    }

    /// ⭐ **D8: focus follows the window to its desk.** macOS ships this
    /// setting and has it on by default — *"when switching to an application,
    /// switch to a Space with open windows for the application"* — and it is
    /// the only option that cannot be silent: the alternative is a click that
    /// focuses something invisible, so nothing appears to happen, which is this
    /// repo's own held-but-not-drawn defect in a new place.
    ///
    /// Returns `true` if the window was found (on this desk or another).
    pub fn reveal(&mut self, w: WindowId) -> bool {
        match self.desks.iter().position(|d| d.slot_of(w).is_some()) {
            Some(i) => {
                self.current = i;
                let slot = self.desks[i].slot_of(w).expect("just found it");
                self.desks[i].set_focus(slot);
                true
            }
            None => false,
        }
    }

    /// Add a desk — the `+` button. The view moves to it, because you asked for
    /// it in order to put something there.
    ///
    /// ⚠⚠ **It is NOT pinned, and that is a correction to §4.4's first
    /// reading.** *"A desk you name is yours and persists empty"* is right, and
    /// `shaped` is what carries it: parcel a desk and it survives emptying. A
    /// desk you made and then walked away from without using is swept like any
    /// other — GNOME's shipped behaviour, and the alternative was discovered to
    /// be worse than untidy: **there is no control that removes a desk**, so a
    /// pinned empty desk would be stranded in the bar with no way out. One rule
    /// — *a desk persists once there is something to persist* — rather than two,
    /// and no verb nobody can reach.
    pub fn add(&mut self) -> DeskId {
        self.push(false)
    }

    /// ⚠⚠ **`kept` is the whole difference between the two callers**, and
    /// getting it wrong was a real defect caught by this module's own gates: an
    /// overflow desk created through [`Self::add`] came out **kept**, so the
    /// sweep in [`Self::sync`] never collected it and every transient window
    /// left a permanent empty desk in the bar. One shared helper with the bit as
    /// an argument, so the two cases cannot drift into each other again.
    fn push(&mut self, kept: bool) -> DeskId {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.desks.push(Desk::new(id, kept));
        self.current = self.desks.len() - 1;
        id
    }

    /// **Move a window onto the desk in view**, into a specific slot — the
    /// taskbar's verb, and the only way a window crosses desks.
    ///
    /// ⭐⭐ Without it, `+` made a desk you could not put anything on: every
    /// taskbar click took you *to* the window (D8) instead of bringing it, and
    /// there is no drag between desks to fall back on.
    ///
    /// ⚠⚠ **Both halves, here, in one call.** [`Desk::place`] knows only about
    /// its own desk, so placing a window that lives on another one leaves it in
    /// **two** slots until the next [`Self::sync`] deduplicates — and `sync`
    /// keeps the FIRST appearance, which is the desk we were taking it *off*.
    /// The move would silently undo itself one frame later. So: take it off
    /// wherever it was, then put it here.
    ///
    /// A displaced occupant is handed back out and parks; the next `sync` fills
    /// it into whatever is free, or gives it a desk if the policy has them.
    pub fn bring(&mut self, slot: usize, w: WindowId) -> bool {
        let here = self.current().id();
        for d in self.desks.iter_mut() {
            if d.id() != here {
                // ⚠ The slot STAYS, empty — a desk remembers its shape.
                if d.vacate(w) {
                    break;
                }
            }
        }
        self.current_mut().place(slot, w).is_some()
    }

    /// Is this the home desk — `desks[0]`, always `kept`, the one a mode with
    /// no desk strip stands on?
    ///
    /// ⚠ Position, not id: the home desk is *the first one*, and ids are never
    /// reused so `id == 1` stops being true of it the day anything can remove
    /// it. (Nothing can today — that is `REFERENCE-WINDOW-PLACEMENT`'s G9 — and
    /// writing the question positionally is what keeps this correct when it can.)
    #[cfg_attr(not(test), allow(dead_code))] // the positional question (G9); only tests ask it today
    pub fn on_home_desk(&self) -> bool {
        self.current == 0
    }

    /// ⭐⭐ **Fold every other desk's windows onto the bench — a mode with no
    /// desks has ONE desk**, and anything standing on a second one is a window
    /// nobody can reach.
    ///
    /// ⚠⚠ **And the one desk is the HOME desk, which is a fix.** It used to be
    /// *the desk in view*, and the desk in view is not something the person
    /// chose — `place_new`'s overflow moves it, so opening one window too many
    /// leaves you standing on desk 4. Fold onto that and a mode with no desk
    /// strip quietly consolidates everything onto a desk whose number is
    /// invisible, then hands it back the next time desks are enabled. That is
    /// the operator's report, exactly:
    ///
    /// > *"I switched from something to desk mode. It has me on desk 2. Desk 1
    /// > is empty. It took all the windows and put everything into desk 2."*
    ///
    /// Desk 1 was empty because the fold had emptied it; desk 2 was full and in
    /// view because an overflow had put him there before he ever left. Nothing
    /// was lost and nothing was random — and neither of those is any use to
    /// somebody who cannot predict it.
    ///
    /// ⇒ **A mode without desks is desk 1, always.** One sentence, it holds on
    /// every path in, and it makes a round trip reversible: leave the desks
    /// mode, come back, and you are where you started rather than wherever the
    /// last overflow left you.
    ///
    /// ⚠⚠ **The operator's report, and it is two defects with one cause**:
    /// *"I switched from scrolling to the fixed tile window, it came up with one
    /// window in and then all the three empty slots — I have to click the
    /// windows to populate the slots."* Under [`Overflow::Park`] the bar draws
    /// **no desk strip** (it is the one thing *Tiled* and *Desks* differ in), so
    /// desks that *Desks* mode created stayed in this collection holding windows
    /// — `display: none`, on a desk with no button, reachable only by guessing
    /// that a taskbar click would fetch them. And [`Self::arrange`] laid out
    /// *the windows on this desk* into a parcel sized for *every open window*,
    /// which is where the three empty slots came from.
    ///
    /// ⇒ Folding is the honest reading of *Tiled*'s own model: one surface, and
    /// a window with nowhere to go **waits in the taskbar, visibly**. A window
    /// that comes off another desk is parked, so [`Self::sync`]'s automatic fill
    /// pulls it into whatever is free on the way through, and the bench holds
    /// the rest where the bar can say so.
    ///
    /// ⚠ The desks themselves are left to the sweep: a disposable one is gone
    /// on this same `sync`, and one the operator **shaped** survives empty (it
    /// is their work) and comes back the moment desks are enabled again.
    ///
    /// Returns how many windows were sent to the bench, so a gate can assert
    /// the branch fired rather than inferring it from geometry — **and so the
    /// renderer can tell whether the surface it is about to draw still holds
    /// what it held a frame ago**, which is what decides an arrange.
    pub fn fold_onto_the_home_desk(&mut self) -> usize {
        // ⚠ FIRST, and the whole correction: the view goes home before
        // anything is taken off a desk, so "the one desk" is a desk the person
        // can name instead of whatever `place_new` last left them on.
        self.current = 0;
        let here = self.desks[0].id();
        let mut moved = 0usize;
        for d in self.desks.iter_mut() {
            if d.id() == here {
                continue;
            }
            for w in d.windows() {
                // ⚠ The slot STAYS, empty — a desk remembers its shape, and
                // this is a mode switch rather than a close.
                if d.vacate(w) {
                    moved += 1;
                }
            }
        }
        moved
    }

    /// **Apply a named arrangement to the desk in view**, laying out every
    /// window that is on it (plus anything parked), in `open`'s order.
    ///
    /// ⚠ **This is the only thing that re-lays a desk, and it is called from
    /// exactly three places** (`crate::shell::dom`): arriving in a slot layout,
    /// changing the arrangement, and the bar's arrangement button. All three
    /// are acts a person performs. Compare `generate()`, which this replaced:
    /// it ran every frame and was indistinguishable from a split (B-40).
    ///
    /// Parked windows are included deliberately: arriving in the layout with
    /// seven windows open must put all seven somewhere visible, and *"arrange
    /// what is open"* is the only answer that does not hide six of them.
    ///
    /// ⭐⭐ **It takes the ARRANGEMENT and not a parcel, and that is a fix
    /// rather than a tidy-up.** The caller used to build the parcel from
    /// `open.len()` while this function laid out a filtered list, so the slot
    /// count and the window list came from two different numbers — *"one window
    /// in and then all the three empty slots"*, every time a window was
    /// somewhere else. Sizing the parcel here, from the list that is actually
    /// going into it, makes the two disagree by construction impossible.
    pub fn arrange(
        &mut self,
        preset: TilePreset,
        main: f64,
        open: &[WindowId],
        overflow: Overflow,
    ) {
        // A bench mode has one desk, so *"the windows on this desk"* has to mean
        // all of them before the list is taken. `sync` folds too — this cannot
        // wait for it, because the fold is what decides the slot count below.
        if overflow == Overflow::Park {
            self.fold_onto_the_home_desk();
        }
        // ⚠⚠ **In `open`'s order — not "the occupants, then the parked".**
        // Caught by this module's own gate, which read `[4, 1, 2, 3]`: the
        // desk's one slot held the newest window (the three before it had each
        // been displaced in turn), so concatenating occupants and parked put
        // window 4 first. The rule the whole surface rests on is that the second
        // taskbar button and the second tile are the same window, and `open` is
        // the only sequence that says so — it is the presentation order the
        // renderer built from the *New windows appear* preference
        // (`crate::shell::windowing::window_order`) and handed to every surface at once.
        //
        // Another desk's windows are NOT pulled in: a desk's parcel is its own
        // (`arranging_does_not_touch_another_desk`). Under `Park` there is no
        // other desk left to pull from — see the fold above.
        let here = self.current().id();
        let windows: Vec<WindowId> = open
            .iter()
            .copied()
            .filter(|w| matches!(self.desk_of(*w), Some(id) if id == here) || self.desk_of(*w).is_none())
            .collect();
        let parcel = parcel_for(preset, windows.len(), main);
        self.current_mut().arrange(parcel, &windows);
    }

    /// Reconcile the desks against what is actually open, then place anything
    /// new — **the one insertion rule** (module docs).
    ///
    /// Four steps, in this order, and the order is the whole content:
    ///
    /// 1. **a window that has closed leaves its slot** — and the slot stays,
    ///    empty. That is the feature: *"the desk remembers its shape even when
    ///    empty"*, cheap for us and impossible for a WM (§1.2). A window that
    ///    somehow appears on two desks keeps the first.
    /// 2. ⭐ **a window that just opened is PLACED, never parked silently.**
    ///    Rule 0 of [`crate::shell::windowing::windowing_mode::resolve_focus`] is this repo's own
    ///    earned lesson: a window that opens where nobody can see it reads as
    ///    *the app failed to load* — found in a browser, with the frame measured
    ///    at 0×0. Hence the decision function's third line always produces
    ///    somewhere, and `Displaced` is visible and reversible.
    /// 3. **empty slots on the desk in view fill from the parked queue**,
    ///    in `open`'s order — the "automatic fill" half that §1.4 found nobody ships
    ///    beside authored slots. Closing a window pulls a parked one in.
    /// 4. **a disposable desk that has emptied, and is not the one you are
    ///    looking at, goes away** (§4.4, GNOME's rule). A desk you made or
    ///    shaped is `kept` and stays, empty, which is the whole point of having
    ///    a desk you can keep.
    ///
    /// ⚠ **Step 3's queue is a snapshot taken AFTER step 2**, and that order is
    /// load-bearing: a window step 2 displaced is in it, so if there is a free
    /// slot elsewhere on the desk it lands there instead of parking.
    pub fn sync(
        &mut self,
        open: &[WindowId],
        newly_opened: Option<WindowId>,
        policy: Policy,
    ) -> Option<Landed> {
        // 1. Drop the departed, and any duplicate. `seen` crosses desks, which
        //    is where "a window is in at most one slot" is enforced globally.
        let mut seen: Vec<WindowId> = Vec::with_capacity(open.len());
        for d in self.desks.iter_mut() {
            d.retain_open(open, &mut seen);
        }

        // 1b. ⭐⭐ **A mode with a bench has one desk, and it is desk 1** — see
        //     [`Self::fold_onto_the_home_desk`]. Here as well as in `arrange`,
        //     because the two switches reach this state differently:
        //     *Desks → Tiled* changes no arrangement, so `arrange` is never
        //     called, and without this the windows on desks 2…n stayed on desks
        //     with no button to reach them.
        if policy.overflow == Overflow::Park {
            self.fold_onto_the_home_desk();
        }

        // 2. The new window gets somewhere visible, whatever it takes.
        let landed = newly_opened
            .filter(|w| open.contains(w) && self.desk_of(*w).is_none())
            .map(|w| self.place_new(w, policy));

        // 3. Automatic fill on the desk in view, in `open`'s order.
        let queue = self.parked(open);
        let mut queue = queue.into_iter();
        let desk = self.current_mut();
        // ⚠⚠ **The focus does not move, and that is a fix.** [`Desk::put`]
        // takes the focus — right for a placement somebody asked for (*"this is
        // where my attention now is"*), wrong for a bulk repair: a fill of four
        // slots left the focus on whichever slot happened to be last, so the
        // ring moved on its own and the NEXT window opened somewhere the person
        // had not pointed at. Part of the operator's *"I've been having windows
        // move spots on me a little bit"*.
        let keep_focus = desk.focus();
        for i in 0..desk.slots().len() {
            if desk.occupant(i).is_none() {
                match queue.next() {
                    Some(w) => {
                        desk.put(i, w);
                    }
                    None => break,
                }
            }
        }
        desk.set_focus(keep_focus);

        // 3b. ⭐⭐ **With desks available, NOTHING stays parked.** The mode's
        //     promise is that there is always somewhere to put a window, so a
        //     window still homeless here — one that arrived parked from a mode
        //     with a bench, which is the only way to reach this — gets a desk
        //     like any other. Found in a browser: switching Tiled → Desks left
        //     a parked window parked, so the bar showed a window "waiting" in a
        //     mode where nothing waits.
        //
        //     ⚠ **The view does NOT follow a re-homing**, unlike a window you
        //     just opened: you did not ask for this, and being teleported to a
        //     desk because a mode switch re-homed something would be the
        //     surprise that `Landed::NewDesk` exists to make deliberate.
        if policy.overflow == Overflow::Desk {
            let homeless = self.parked(open);
            if !homeless.is_empty() {
                let stay = self.current().id();
                for w in homeless {
                    self.place_new(w, policy);
                }
                if let Some(i) = self.desks.iter().position(|d| d.id() == stay) {
                    self.current = i;
                }
            }
        }

        // 4a. ⭐⭐ **A vacant desk that did not SHAPE its own parcel collapses
        //     back to one slot** — which is the backdrop. Found in a browser:
        //     closing every window left the *arrangement's* six empty slots on
        //     screen, six dashed cards with a `×` each and no welcome, because
        //     nothing re-lays a desk any more. Nobody had made those places; an
        //     arrangement had. A desk you divided by hand keeps its shape empty
        //     (`Desk::shaped`), which is the feature — this is only about the
        //     shape nobody asked for.
        for d in self.desks.iter_mut() {
            if d.is_vacant() && !d.shaped() && d.slots().len() > 1 {
                d.arrange(Parcel::Slot, &[]);
            }
        }

        // 4b. Sweep the disposable desks that have emptied behind you.
        let current_id = self.current().id();
        self.desks.retain(|d| d.kept() || !d.is_vacant() || d.id() == current_id);
        if let Some(i) = self.desks.iter().position(|d| d.id() == current_id) {
            self.current = i;
        } else {
            self.current = 0;
        }
        debug_assert!(!self.desks.is_empty(), "the home desk was swept");

        landed
    }

    /// §2.3's three lines, and the only place a new window's home is decided.
    fn place_new(&mut self, w: WindowId, policy: Policy) -> Landed {
        let focus = self.current().focus();

        // 1. An empty slot, nearest where you are looking.
        if let Some(slot) = self.current().empty_slot_near(focus) {
            self.current_mut().put(slot, w);
            return Landed::Slot(slot);
        }

        // 2. Divide the slot you are looking at — if both halves stay usable.
        if policy.insertion == Insertion::AutoSplit {
            if let Some(dir) = self.current().auto_split_dir(focus, policy.surface, policy.min) {
                let desk = self.current_mut();
                if desk.split(focus, dir) {
                    let slot = desk.focus();
                    desk.put(slot, w);
                    return Landed::Divided(slot);
                }
            }
        }

        // 3. Overflow.
        match policy.overflow {
            // ⚠ A NEW desk, never an older one that happens to have a hole.
            // *"Desks fill, otherwise new windows go to new desks"* — and
            // jumping the operator back to desk 1 because something there is
            // empty is the surprising reading of that sentence, not the useful
            // one. (It also keeps the act reversible: the new desk is
            // disposable, so closing the window undoes the whole thing.)
            Overflow::Desk => {
                // ⚠ DISPOSABLE (`push(false)`), not `add()`: a desk overflow
                // made, which then empties behind you, has to go away again —
                // §4.4's churn applies to unnamed desks only, and this is the
                // one place an unnamed desk is born.
                let id = self.push(false);
                self.current_mut().put(0, w);
                Landed::NewDesk(id)
            }
            // The bench. Rule 0 says the NEW window must be the visible one, so
            // the occupant of the focused slot is what parks — and the taskbar
            // is where it exists until a slot frees up or you click it back.
            Overflow::Park => {
                let displaced = self.current_mut().put(focus, w);
                match displaced {
                    Some(prev) => Landed::Displaced(prev),
                    // `put` on a slot that turned out to be empty — only
                    // reachable if step 1 and this disagreed, which they
                    // cannot; kept as a value rather than an `expect`.
                    None => Landed::Slot(focus),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::windowing::parcel::Dir;
    use crate::shell::windowing::tiling::{parcel_for, TilePreset, MAIN_DEFAULT};

    const SURFACE: Surface = Surface { w: 1600.0, h: 900.0 };

    fn policy(insertion: Insertion, overflow: Overflow) -> Policy {
        Policy { insertion, overflow, surface: SURFACE, min: MinTile::DEFAULT }
    }

    /// Open a window the way the renderer does: extend the open set, then sync.
    fn open_one(d: &mut Desks, open: &mut Vec<WindowId>, p: Policy) -> Option<Landed> {
        let id = (open.len() + 1) as WindowId;
        open.push(id);
        d.sync(open, Some(id), p)
    }

    fn assert_consistent(d: &Desks, open: &[WindowId], what: &str) {
        let mut placed: Vec<WindowId> =
            d.desks.iter().flat_map(|k| k.windows()).collect();
        let mut uniq = placed.clone();
        uniq.sort_unstable();
        uniq.dedup();
        placed.sort_unstable();
        assert_eq!(placed, uniq, "{what}: a window is on two desks: {placed:?}");
        for w in &placed {
            assert!(open.contains(w), "{what}: desk holds closed window {w}");
        }
        assert!(!d.desks.is_empty(), "{what}: no desks left");
        assert!(d.current < d.desks.len(), "{what}: current desk is out of range");
        let mut ids: Vec<DeskId> = d.desks.iter().map(|k| k.id()).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n, "{what}: two desks share an id");
    }

    // -- the operator's model: one window, one desk -------------------------

    /// ⭐⭐ *"Desks would fill, otherwise new windows go to new desks, and new
    /// desks are one-to-one with windows."* The sentence, as a gate.
    #[test]
    fn with_fill_slots_and_desk_overflow_each_window_gets_its_own_desk() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for n in 1..=4 {
            let landed = open_one(&mut d, &mut open, p);
            assert_eq!(d.roster().len(), n, "window {n} should be on desk {n}: {:?}", d.roster());
            if n > 1 {
                assert!(matches!(landed, Some(Landed::NewDesk(_))), "{landed:?}");
            }
            // ⭐ The view FOLLOWS — §1.7, and the thing that makes overflow not
            // feel like the window vanished.
            assert_eq!(
                d.current().windows(),
                vec![n as WindowId],
                "the view did not follow the new window"
            );
            assert!(d.parked(&open).is_empty(), "nothing parks when desks are available");
            assert_consistent(&d, &open, "one-per-desk");
        }
    }

    /// …and a desk you PARCELLED holds as many windows as it has slots before
    /// anything overflows. The pairing §1.4 says nobody ships.
    #[test]
    fn a_parcelled_desk_fills_its_slots_before_overflowing() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p); // window 1 on desk 1
        // Make three more places by hand.
        assert!(d.current_mut().split(0, Dir::Right));
        assert!(d.current_mut().split(1, Dir::Down));
        assert!(d.current_mut().split(2, Dir::Right));
        assert_eq!(d.current().slots().len(), 4);

        for n in 2..=4 {
            open_one(&mut d, &mut open, p);
            assert_eq!(d.roster().len(), 1, "window {n} should have filled a slot, not made a desk");
            assert_consistent(&d, &open, "filling slots");
        }
        assert_eq!(d.current().windows().len(), 4);
        // The fifth has nowhere to go on this desk: a new desk, and we follow.
        let landed = open_one(&mut d, &mut open, p);
        assert!(matches!(landed, Some(Landed::NewDesk(_))), "{landed:?}");
        assert_eq!(d.roster().len(), 2);
        assert_eq!(d.current().windows(), vec![5]);
        assert_consistent(&d, &open, "after overflow");
    }

    // -- auto-split: i3, with a floor ---------------------------------------

    /// ⭐ `AutoSplit` divides **the slot you are looking at** and nothing else
    /// moves — which is the operator's complaint about the generator, answered:
    /// *"every tile moves, so it reads as it split"*.
    #[test]
    fn auto_split_divides_the_focused_slot_and_leaves_the_others_alone() {
        let p = policy(Insertion::AutoSplit, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        let landed = open_one(&mut d, &mut open, p);
        assert!(matches!(landed, Some(Landed::Divided(_))), "{landed:?}");
        assert_eq!(d.current().slots().len(), 2);

        // Three columns' worth of geometry, then a fourth window divides ONE of
        // them: the rects of the untouched tiles are unchanged.
        let before = d.current().parcel().rects();
        let landed = open_one(&mut d, &mut open, p);
        assert!(matches!(landed, Some(Landed::Divided(_))), "{landed:?}");
        let after = d.current().parcel().rects();
        let untouched = before
            .iter()
            .filter(|r| after.iter().any(|a| (a.x - r.x).abs() < 1e-9 && (a.w - r.w).abs() < 1e-9))
            .count();
        assert!(
            untouched >= 1,
            "dividing one slot re-laid every tile: {before:?} -> {after:?}"
        );
        assert_consistent(&d, &open, "auto-split");
    }

    /// ⭐⭐ **The floor, and what it buys.** Splitting stops once the halves
    /// would be unusable, and then the answer is a new desk rather than a
    /// sliver — which is the thing a WM cannot afford to do (§1.1).
    #[test]
    fn auto_split_stops_at_the_minimum_tile_and_overflows_to_a_desk() {
        let p = policy(Insertion::AutoSplit, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        // ⚠ **Opened until the floor is REACHED, not a fixed count** — the
        // first version of this gate asserted the fifth window overflows,
        // reasoning that 1600×900 with a 300×180 floor is 2×2. Wrong, and the
        // run said so (`Divided(4)`): the cascade halves alternating axes, so
        // 400×450 still divides to 400×225, which is above the floor. The claim
        // worth gating is not *where* splitting stops but that it DOES, that it
        // is not immediate, and that the fallback is a desk.
        let mut landed = None;
        let mut n = 0usize;
        while n < 40 {
            n += 1;
            landed = open_one(&mut d, &mut open, p);
            if matches!(landed, Some(Landed::NewDesk(_))) {
                break;
            }
        }
        assert!(
            matches!(landed, Some(Landed::NewDesk(_))),
            "splitting never stopped: {n} windows and still {landed:?}"
        );
        assert!(n > 4, "it overflowed at window {n} — the surface had room to divide");
        assert!(n < 40, "splitting never hit the floor");
        // Every tile on the full desk is still at or above the minimum.
        let first = &d.desks[0];
        for slot in 0..first.slots().len() {
            let (w, h) = first.slot_size(slot, SURFACE).expect("a slot");
            assert!(
                w >= MinTile::DEFAULT.w && h >= MinTile::DEFAULT.h,
                "slot {slot} is {w}x{h}, below the minimum"
            );
        }
        assert_consistent(&d, &open, "at the floor");
    }

    /// ⚠ **A surface too small to divide at all still has to open the window.**
    /// Rule 0: it displaces and the occupant parks, visibly — never a window
    /// opening where nobody can see it.
    #[test]
    fn on_a_tiny_surface_with_no_desks_the_new_window_displaces_and_is_visible() {
        let p = Policy {
            insertion: Insertion::AutoSplit,
            overflow: Overflow::Park,
            surface: Surface { w: 420.0, h: 300.0 },
            min: MinTile::DEFAULT,
        };
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        let landed = open_one(&mut d, &mut open, p);
        assert_eq!(landed, Some(Landed::Displaced(1)));
        assert_eq!(d.current().windows(), vec![2], "the NEW window must be the visible one");
        assert_eq!(d.parked(&open), vec![1]);
        assert_consistent(&d, &open, "displaced");
    }

    // -- parking, and the way back ------------------------------------------

    /// Closing a window pulls a parked one into the vacancy — the automatic
    /// fill, which is the half KWin and FancyZones do not have.
    #[test]
    fn closing_a_window_pulls_a_parked_one_into_the_free_slot() {
        let p = policy(Insertion::FillSlots, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        d.current_mut().split(0, Dir::Right);
        open_one(&mut d, &mut open, p); // fills the new slot
        open_one(&mut d, &mut open, p); // displaces; somebody parks
        assert_eq!(d.parked(&open).len(), 1, "{:?}", d.current().slots());

        let gone = d.current().occupant(0).expect("slot 0 is occupied");
        open.retain(|w| *w != gone);
        d.sync(&open, None, p);
        assert!(
            d.parked(&open).is_empty(),
            "the parked window was not pulled in: {:?}",
            d.current().slots()
        );
        assert_consistent(&d, &open, "after the automatic fill");
    }

    /// ⭐ D8: clicking a window that is on another desk takes you there.
    #[test]
    fn revealing_a_window_switches_to_the_desk_it_is_on() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        open_one(&mut d, &mut open, p);
        assert_eq!(d.roster().len(), 2);
        assert_eq!(d.current().windows(), vec![2]);

        assert!(d.reveal(1));
        assert_eq!(d.current().windows(), vec![1], "the view did not follow");
        assert_eq!(d.current().focus(), d.current().slot_of(1).unwrap());
        assert!(!d.reveal(99), "a window nobody has cannot be revealed");
    }

    /// ⭐⭐ **The only way a window crosses desks**, and the gate that would
    /// have caught the one-frame undo: `Desk::place` knows only about its own
    /// desk, so a naive implementation leaves the window in two slots and the
    /// next `sync` keeps the FIRST — the desk it was being taken off.
    #[test]
    fn bringing_a_window_from_another_desk_takes_it_off_that_desk() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p); // desk 1, window 1
        open_one(&mut d, &mut open, p); // desk 2, window 2
        // A place to put it, on the desk we are standing on (desk 2).
        d.current_mut().split(0, Dir::Right);
        let slot = d.current().empty_slot_near(d.current().focus()).expect("an empty slot");

        assert!(d.bring(slot, 1));
        assert_eq!(d.desk_of(1), Some(d.current().id()), "the window did not arrive");
        // ⭐ And it SURVIVES the next frame, which is the half a naive
        // implementation gets wrong.
        d.sync(&open, None, p);
        assert_eq!(d.desk_of(1), Some(d.current().id()), "the move undid itself");
        assert_eq!(d.current().windows().len(), 2);
        assert_consistent(&d, &open, "after a cross-desk move");
        // The desk it came off kept its shape and is now empty of windows…
        // and, having nothing to keep, is swept once we are not on it.
        assert!(d.roster().len() <= 2);
    }

    // -- churn: which desks survive -----------------------------------------

    /// ⭐⭐ **GNOME's rule, and the half of §4.4 that is buildable today.** A
    /// desk with nothing to keep goes when you leave it; a desk you PARCELLED
    /// persists empty — *"the desk remembers its shape even when empty, which
    /// is cheap for us and impossible for a WM"*.
    #[test]
    fn a_desk_with_nothing_to_keep_goes_when_it_empties_and_a_shaped_one_stays() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p); // desk 1, window 1
        open_one(&mut d, &mut open, p); // desk 2 (overflow), window 2
        assert_eq!(d.roster().len(), 2);

        // Go home, then close window 2. Desk 2 is empty, unshaped, and not in
        // view — it goes.
        assert!(d.reveal(1));
        open.retain(|w| *w != 2);
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 1, "an empty unshaped desk survived: {:?}", d.roster());
        assert_consistent(&d, &open, "after the sweep");

        // A desk you parcelled survives the same treatment.
        let shaped = d.add();
        d.current_mut().split(0, Dir::Down);
        assert_eq!(d.roster().len(), 2);
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 2, "a shaped desk must not be swept");
        assert!(d.reveal(1));
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 2, "…not even once you look away");
        assert!(d.roster().iter().any(|(id, _, _)| *id == shaped));
    }

    /// ⚠ **The desk you are LOOKING AT is never swept**, even empty and
    /// disposable — otherwise overflowing to a new desk and then closing that
    /// window would teleport you somewhere else while you were standing there.
    #[test]
    fn the_desk_in_view_is_never_swept_from_under_you() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        open_one(&mut d, &mut open, p); // desk 2, in view, disposable
        let here = d.current().id();
        open.retain(|w| *w != 2);
        d.sync(&open, None, p);
        assert_eq!(d.current().id(), here, "the desk in view was swept");
        assert_eq!(d.roster().len(), 2);
        // Leave, and now it may go.
        assert!(d.reveal(1));
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 1);
    }

    /// An id is never reused, so a taskbar button cannot start pointing at a
    /// different desk (§4.4: the id is not the position).
    #[test]
    fn desk_ids_are_never_reused_after_a_sweep() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        open_one(&mut d, &mut open, p);
        let second = d.current().id();
        assert!(d.reveal(1));
        open.retain(|w| *w != 2);
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 1);
        open.push(2);
        d.sync(&open, Some(2), p);
        assert_ne!(d.current().id(), second, "a swept desk's id came back");
    }

    /// ⚠ **There is no verb that removes a desk, and `add` is unpinned because
    /// of it** (see `Desks::add`). The two gates that used to live here —
    /// *the last desk cannot be removed* and *removing the desk in view leaves
    /// you somewhere real* — went with the method they tested. What replaced
    /// them is the sweep: a desk goes when it has nothing to keep and you are
    /// not standing on it, which is reachable from the bar and therefore
    /// testable from it.
    #[test]
    fn a_desk_you_made_and_did_not_use_is_swept_like_any_other() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        let made = d.add();
        assert_eq!(d.roster().len(), 2);
        // Still there while you are on it — never swept from under you.
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 2, "the desk in view was swept");
        // Leave without using it: there is nothing to keep.
        assert!(d.reveal(1));
        d.sync(&open, None, p);
        assert_eq!(d.roster().len(), 1, "an unused desk survived being left");

        // …but parcel it and it persists empty, which is §4.4's promise.
        let made2 = d.add();
        d.current_mut().split(0, Dir::Right);
        assert!(d.current().shaped());
        assert!(d.reveal(1));
        d.sync(&open, None, p);
        assert!(
            d.roster().iter().any(|(id, _, _)| *id == made2),
            "a desk the operator parcelled was swept: {:?}",
            d.roster()
        );
        assert_ne!(made, made2, "a swept desk's id came back");
    }

    // -- arrange, and what it does NOT do -----------------------------------

    /// ⭐ Arriving in the layout with several windows open puts them all
    /// somewhere visible — including whatever was parked.
    #[test]
    fn arranging_lays_out_everything_that_is_open_including_the_parked() {
        let p = policy(Insertion::FillSlots, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..4 {
            open_one(&mut d, &mut open, p);
        }
        // One slot, four windows: three are parked.
        assert_eq!(d.parked(&open).len(), 3, "{:?}", d.current().slots());
        d.arrange(TilePreset::Grid, MAIN_DEFAULT, &open, Overflow::Park);
        assert!(d.parked(&open).is_empty(), "arrange left a window parked");
        assert_eq!(d.current().windows(), open);
        assert_consistent(&d, &open, "after arrange");
    }

    /// ⭐⭐ **THE OPERATOR'S REPORT, as a gate**: *"I switched from scrolling to
    /// the fixed tile window — it came up with one window in and then all the
    /// three empty slots. I have to click the windows to populate the slots."*
    ///
    /// Four windows across four desks (the *Desks* mode's own doing), then the
    /// mode switches to one with a bench. Every open window has to end up in a
    /// slot — the arrangement has four of them — with nothing on another desk
    /// and nothing on the bench.
    ///
    /// ⚠ It fails in **two** distinguishable ways without the fix, which is why
    /// both halves are asserted: without the fold the other desks keep their
    /// windows (`windows().len() == 1`), and without sizing the parcel from the
    /// laid-out list the slot count comes from the open count (four slots, one
    /// window) — the three empty slots the report names.
    #[test]
    fn switching_to_a_bench_mode_brings_every_window_onto_the_one_desk() {
        let desks_mode = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..4 {
            open_one(&mut d, &mut open, desks_mode);
        }
        assert_eq!(d.roster().len(), 4, "the premise: one window per desk");

        // Arriving in the slot layout applies the arrangement (`crate::shell::dom`'s
        // `last_arranged`), and then the frame syncs.
        let tiled = policy(Insertion::AutoSplit, Overflow::Park);
        d.arrange(TilePreset::Grid, MAIN_DEFAULT, &open, Overflow::Park);
        d.sync(&open, None, tiled);

        assert_eq!(
            d.current().windows(),
            open,
            "every window should be in a slot, in spawn order: {:?}",
            d.current().slots()
        );
        assert!(d.parked(&open).is_empty(), "a window was left on the bench: {:?}", d.roster());
        assert!(
            d.current().slots().iter().all(|s| s.is_some()),
            "an empty slot survived with a window off screen: {:?}",
            d.current().slots()
        );
        assert_consistent(&d, &open, "after the fold");
    }

    /// …and the switch that applies **no** arrangement at all. *Desks → Tiled*
    /// changes one axis and nothing else, so the preset has not moved and
    /// `arrange` is never called — `sync` is the only thing that runs, and it
    /// has to fold anyway or the windows are on desks with no button.
    #[test]
    fn desks_to_tiled_without_an_arrange_still_leaves_nothing_on_an_unreachable_desk() {
        let desks_mode = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..3 {
            open_one(&mut d, &mut open, desks_mode);
        }
        assert_eq!(d.roster().len(), 3);
        // ⚠ **Two places on the HOME desk**, because that is where the fold
        // lands — so the fill has somewhere to put one of them and the bench
        // takes the rest. (This used to shape the desk in view, back when the
        // fold targeted it; see `a_bench_mode_always_stands_on_the_home_desk`
        // for why that moved.)
        assert!(d.show(0), "stand on the home desk to shape it");
        d.current_mut().split(0, Dir::Right);
        assert!(d.show(2), "…and go back to the desk the last overflow left us on");

        let tiled = policy(Insertion::AutoSplit, Overflow::Park);
        d.sync(&open, None, tiled);
        // ⚠ **The claim is about WINDOWS, not about the desk count.** A desk
        // other than the home one may still be in the collection — vacant, with
        // no button, if the operator shaped it — and that is harmless precisely
        // because the fold runs on every frame: nothing can be standing on it.
        let here = d.current().id();
        assert!(d.on_home_desk(), "a bench mode stands on desk 1: {:?}", d.roster());
        assert!(
            open.iter().all(|w| d.desk_of(*w).is_none_or(|id| id == here)),
            "a window is on a desk with no button: {:?}",
            open.iter().map(|w| (*w, d.desk_of(*w))).collect::<Vec<_>>()
        );
        assert_eq!(d.current().windows().len(), 2, "{:?}", d.current().slots());
        // The third is on the bench — where the bar names it, which is the
        // whole difference from being on a desk nobody can see.
        assert_eq!(d.parked(&open).len(), 1);
        assert_consistent(&d, &open, "after a Desks→Tiled switch");
    }

    /// ⭐⭐ **THE OPERATOR'S REPORT, as a test.**
    ///
    /// > *"I switched from something to desk mode. It has me on desk 2. Desk 1
    /// > is empty. It took all the windows and put everything into desk 2."*
    ///
    /// Three windows in the desks mode puts the view on desk 3, because that is
    /// where the last overflow landed (`Landed::NewDesk`, and the view follows
    /// deliberately). Switch to a mode with no desk strip and the fold used to
    /// consolidate everything onto **that** desk — invisible, un-named, and
    /// still in view when desks came back, with the home desk sitting empty
    /// above it.
    ///
    /// Now: a mode without desks is desk 1, and the round trip is reversible.
    #[test]
    fn a_bench_mode_always_stands_on_the_home_desk() {
        let desks_mode = policy(Insertion::FillSlots, Overflow::Desk);
        let bench = policy(Insertion::AutoSplit, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..3 {
            open_one(&mut d, &mut open, desks_mode);
        }
        assert!(!d.on_home_desk(), "the overflow should have moved the view off desk 1");
        let away = d.current().id();

        // Leave for a bench mode.
        d.sync(&open, None, bench);
        assert!(d.on_home_desk(), "a bench mode stands on desk 1: {:?}", d.roster());
        assert_ne!(away, d.current().id());
        // …and the home desk is the one holding a window, not the empty one.
        assert_eq!(d.current().windows().len(), 1, "{:?}", d.current().slots());
        assert_eq!(d.parked(&open).len(), 2, "the other two wait on the bench");
        assert_consistent(&d, &open, "in the bench mode");

        // Come back. Nothing teleports: you are still on desk 1, which is where
        // you were when you left, and the two benched windows get desks again
        // (`sync` step 3b) rather than staying "waiting" in a mode where
        // nothing waits.
        d.sync(&open, None, desks_mode);
        assert!(d.on_home_desk(), "coming back must not move the view: {:?}", d.roster());
        assert!(d.parked(&open).is_empty(), "nothing stays parked with desks available");
        assert_consistent(&d, &open, "back in the desks mode");
    }

    /// ⚠ The fold is **idempotent**, which is what lets the renderer call it to
    /// learn whether anything moved and still let `sync` and `arrange` call it
    /// again on the same frame.
    #[test]
    fn folding_twice_moves_nothing_the_second_time() {
        let desks_mode = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..3 {
            open_one(&mut d, &mut open, desks_mode);
        }
        assert_eq!(d.fold_onto_the_home_desk(), 2, "two windows were on other desks");
        assert_eq!(d.fold_onto_the_home_desk(), 0, "the second fold must be a no-op");
        assert!(d.on_home_desk());
    }

    /// ⚠ A desk the operator **shaped** is not destroyed by the fold — it goes
    /// empty and comes back the moment desks are enabled again.
    ///
    /// ⚠⚠ And its window lands on **the bench, not in a new split**: the surface
    /// in view is full, and `AutoSplit` divides for a window somebody just
    /// opened, never for one a mode switch re-homed. Re-laying the surface
    /// nobody touched would be the generator's sin (B-40) in a new place; the
    /// taskbar saying *"waiting"* is the honest answer.
    #[test]
    fn the_fold_empties_a_shaped_desk_without_losing_it() {
        let desks_mode = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, desks_mode); // desk 1, window 1
        let shaped = d.add();
        d.current_mut().split(0, Dir::Right); // …and it is the operator's now
        open_one(&mut d, &mut open, desks_mode); // window 2, onto desk 2
        assert_eq!(d.desk_of(2), Some(shaped));

        assert!(d.reveal(1), "stand on the home desk");
        let tiled = policy(Insertion::AutoSplit, Overflow::Park);
        d.sync(&open, None, tiled);
        assert!(
            d.roster().iter().any(|(id, _, n)| *id == shaped && *n == 0),
            "the shaped desk should still be there, empty: {:?}",
            d.roster()
        );
        assert_eq!(d.desk_of(2), None, "window 2 should be on the bench, not on a hidden desk");
        assert_eq!(d.parked(&open), vec![2]);
        assert_consistent(&d, &open, "after folding a shaped desk");
    }

    /// ⚠ **The fold is for bench modes only.** With desks available it must not
    /// run: dragging every window onto one desk is the opposite of the mode.
    #[test]
    fn the_fold_never_runs_where_desks_are_available() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..3 {
            open_one(&mut d, &mut open, p);
        }
        let before = d.roster();
        d.sync(&open, None, p);
        assert_eq!(d.roster(), before, "a sync in the desks mode moved a window");
        assert_eq!(d.current().windows().len(), 1);
    }

    /// ⚠ **An automatic fill does not move the focus.** `Desk::put` takes it,
    /// which is right for a placement somebody asked for and wrong for a
    /// repair — and the focus is where the NEXT window goes, so a fill that
    /// moved it made the surface unpredictable (*"windows move spots on me"*).
    #[test]
    fn the_automatic_fill_leaves_the_focus_where_the_person_put_it() {
        let p = policy(Insertion::FillSlots, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        // Three places; two of them empty, with windows waiting on the bench.
        d.current_mut().split(0, Dir::Right);
        d.current_mut().split(1, Dir::Right);
        for _ in 0..2 {
            open.push((open.len() + 1) as WindowId);
        }
        d.current_mut().set_focus(0);
        d.sync(&open, None, p);
        assert_eq!(
            d.current().focus(),
            0,
            "the fill moved the focus: {:?}",
            d.current().slots()
        );
    }

    /// ⚠ **Arrange touches the desk in VIEW only.** Another desk's parcel is
    /// its own, and changing the arrangement setting must not reach across and
    /// re-lay a desk you are not looking at.
    #[test]
    fn arranging_does_not_touch_another_desk() {
        let p = policy(Insertion::FillSlots, Overflow::Desk);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        open_one(&mut d, &mut open, p);
        d.current_mut().split(0, Dir::Down);
        let home_parcel = d.desks[0].parcel().clone();
        open_one(&mut d, &mut open, p); // hmm: fills the empty slot, no new desk
        open_one(&mut d, &mut open, p); // now a new desk
        assert_eq!(d.roster().len(), 2);
        d.arrange(TilePreset::Columns, MAIN_DEFAULT, &open, Overflow::Desk);
        assert_eq!(d.desks[0].parcel(), &home_parcel, "the home desk was re-laid");
    }

    // -- the invariant, under a long session --------------------------------

    /// ⭐ **The phase-change gate (F5).** Two desks and two windows pass almost
    /// anything; the states a person reaches are forty clicks deep, with
    /// windows opening and closing and desks coming and going in between. A
    /// fixed LCG, so the sequence is identical on every run.
    #[test]
    fn the_invariant_survives_a_long_mixed_session() {
        let mut d = Desks::new();
        let mut open: Vec<WindowId> = Vec::new();
        let mut next_id: WindowId = 1;
        let mut seed = 0x1027_2026u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let policies = [
            policy(Insertion::FillSlots, Overflow::Desk),
            policy(Insertion::AutoSplit, Overflow::Park),
            policy(Insertion::AutoSplit, Overflow::Desk),
            policy(Insertion::FillSlots, Overflow::Park),
        ];
        let (mut most_desks, mut most_windows, mut deepest) = (0usize, 0usize, 0usize);
        for step in 0..80 {
            // ⚠ The POLICY changes mid-walk, because a mode switch is a thing
            // people do and the two policies' states have to be reachable from
            // each other.
            let p = policies[rnd() % policies.len()];
            most_desks = most_desks.max(d.roster().len());
            most_windows = most_windows.max(open.len());
            deepest = deepest.max(d.current().slots().len());
            let n = d.current().slots().len();
            match rnd() % 10 {
                0 | 1 | 6 | 7 => {
                    let id = next_id;
                    next_id += 1;
                    open.push(id);
                    d.sync(&open, Some(id), p);
                }
                2 if !open.is_empty() => {
                    let i = rnd() % open.len();
                    open.remove(i);
                    d.sync(&open, None, p);
                }
                3 => {
                    d.current_mut().split(rnd() % n, crate::shell::windowing::parcel::Dir::ALL[rnd() % 4]);
                }
                4 if n > 1 => {
                    if let Some(Some(w)) = d.current_mut().remove_slot(rnd() % n) {
                        // Its occupant is parked now; the next sync re-homes it.
                        assert!(open.contains(&w));
                    }
                }
                5 => {
                    if rnd() % 3 == 0 {
                        d.add();
                    } else {
                        let i = rnd() % d.roster().len();
                        d.show(i);
                    }
                }
                8 => {
                    let bounds = d.current().parcel().boundaries();
                    if !bounds.is_empty() {
                        let b = bounds[rnd() % bounds.len()].clone();
                        d.current_mut().resize(&b.path, b.edge, (rnd() % 1000) as f64 / 1000.0);
                    }
                }
                _ => {
                    if !open.is_empty() {
                        let w = open[rnd() % open.len()];
                        if rnd() % 2 == 0 {
                            d.reveal(w);
                        } else {
                            let slot = rnd() % d.current().slots().len();
                            if let Some(Some(displaced)) = d.current_mut().place(slot, w) {
                                assert!(open.contains(&displaced));
                            }
                        }
                    }
                }
            }
            d.sync(&open, None, p);
            assert_consistent(&d, &open, &format!("step {step}"));
        }
        assert!(
            most_desks >= 3 && most_windows >= 4 && deepest >= 3,
            "the session stayed trivial — reached {most_desks} desks, {most_windows} windows, \
             {deepest} slots"
        );
    }

    /// ⭐⭐ **The browser finding, as a gate**: a window that arrives parked —
    /// from a mode that has a bench — gets a desk, because this mode's promise
    /// is that there is always somewhere to put one. And the view stays put,
    /// because nobody asked to be moved.
    #[test]
    fn nothing_stays_parked_once_desks_are_available() {
        let bench = policy(Insertion::FillSlots, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..3 {
            open_one(&mut d, &mut open, bench);
        }
        assert_eq!(d.parked(&open).len(), 2, "one slot, three windows");

        let here = d.current().id();
        d.sync(&open, None, policy(Insertion::FillSlots, Overflow::Desk));
        assert!(d.parked(&open).is_empty(), "a window stayed parked where desks exist");
        assert_eq!(d.roster().len(), 3);
        assert_eq!(d.current().id(), here, "re-homing moved the view");
        assert_consistent(&d, &open, "after re-homing");
    }

    /// ⭐⭐ **The browser finding, as a gate.** Closing every window left the
    /// arrangement's six empty slots on screen — six dashed cards with a `×`
    /// each and no welcome — because nothing re-lays a desk any more. A shape
    /// the operator did not make is not worth remembering.
    #[test]
    fn a_vacant_desk_collapses_to_the_backdrop_unless_the_operator_shaped_it() {
        let p = policy(Insertion::FillSlots, Overflow::Park);
        let (mut d, mut open) = (Desks::new(), Vec::new());
        for _ in 0..4 {
            open_one(&mut d, &mut open, p);
        }
        d.arrange(TilePreset::Rows, MAIN_DEFAULT, &open, Overflow::Park);
        assert_eq!(d.current().slots().len(), 4);

        // Close everything. The arrangement's places are nobody's work.
        open.clear();
        d.sync(&open, None, p);
        assert_eq!(
            d.current().slots().len(),
            1,
            "an arrangement's empty slots survived an empty desk: {:?}",
            d.current().slots()
        );
        assert!(d.current().is_vacant());

        // …but a parcel the operator divided by hand DOES survive emptying.
        open.push(1);
        d.sync(&open, Some(1), p);
        d.current_mut().split(0, Dir::Right);
        assert!(d.current().shaped());
        open.clear();
        d.sync(&open, None, p);
        assert_eq!(
            d.current().slots().len(),
            2,
            "a desk the operator shaped forgot its shape when it emptied"
        );
    }

    #[test]
    fn a_fresh_surface_is_one_kept_home_desk() {
        let d = Desks::new();
        assert_eq!(d.roster().len(), 1);
        assert!(d.current().kept(), "the home desk must never be swept");
        assert_eq!(d.roster(), vec![(1, true, 0)]);
        assert_eq!(d, Desks::default());
    }

    // -- `should_arrange` — the three rules, as a truth table --------------

    fn ask(arriving: bool, changed: bool, folded: usize, overflow: Overflow, shaped: bool)
        -> ArrangeAsk
    {
        ArrangeAsk { arriving, arrangement_changed: changed, folded, overflow, shaped }
    }

    /// ⭐ RULE 1. Choosing an arrangement always applies it — including onto a
    /// parcel the operator shaped, because *applying an arrangement is how you
    /// give a shape up*. If this ever stopped beating `shaped`, the bar's
    /// arrangement button would silently do nothing on exactly the desks
    /// somebody had worked on.
    #[test]
    fn choosing_an_arrangement_always_applies_it() {
        for overflow in [Overflow::Park, Overflow::Desk] {
            for shaped in [false, true] {
                for arriving in [false, true] {
                    assert!(
                        should_arrange(ask(arriving, true, 0, overflow, shaped)),
                        "{overflow:?} shaped={shaped} arriving={arriving}"
                    );
                }
            }
        }
    }

    /// ⭐⭐ RULE 2 — **the operator's round trip.** Hand-split a desk, go to the
    /// scrolling column to read something, come back: your splits are still
    /// there. The reference doc promised this and the code did the opposite,
    /// because leaving the layout cleared `last_arranged` and arriving re-laid
    /// unconditionally.
    #[test]
    fn a_parcel_the_operator_shaped_survives_a_mode_round_trip() {
        for overflow in [Overflow::Park, Overflow::Desk] {
            assert!(
                !should_arrange(ask(true, false, 0, overflow, true)),
                "arriving back on a shaped desk must not re-lay it ({overflow:?})"
            );
            assert!(
                !should_arrange(ask(false, false, 3, overflow, true)),
                "nor may a fold re-lay it ({overflow:?})"
            );
        }
    }

    /// ⭐⭐ RULE 3 — **arriving in the desks mode spreads, it does not tile.**
    /// *"Then I went to desks, and then it went to main window and a side
    /// column"* — a stored preset applied on the way in, which is not what the
    /// mode promises. With no arrange, `sync` step 3b gives each homeless window
    /// a desk of its own.
    #[test]
    fn arriving_in_the_desks_mode_does_not_apply_an_arrangement() {
        assert!(!should_arrange(ask(true, false, 0, Overflow::Desk, false)));
        // …and a bench mode, which has nowhere but the bench, does.
        assert!(should_arrange(ask(true, false, 0, Overflow::Park, false)));
    }

    /// ⭐ A fold that moved something means the parcel in view is being asked to
    /// hold windows it was not holding — so a bench mode re-lays it. Without
    /// this, *Desks → Tiled* with five one-window desks gives you one window on
    /// screen and four named as *waiting*, which is the shape of the report
    /// this whole arc started from.
    #[test]
    fn a_fold_that_moved_windows_re_lays_a_bench_surface() {
        assert!(should_arrange(ask(false, false, 1, Overflow::Park, false)));
        // …and a fold that moved NOTHING leaves the surface alone, which is
        // what keeps *Desks ↔ Tiled* free when there is only one desk.
        assert!(!should_arrange(ask(false, false, 0, Overflow::Park, false)));
    }

    /// An ordinary frame in a slot layout does nothing to the desk — the
    /// property B-40 was closed by, stated over this decision.
    #[test]
    fn a_frame_nobody_asked_anything_of_never_arranges() {
        for overflow in [Overflow::Park, Overflow::Desk] {
            for shaped in [false, true] {
                assert!(
                    !should_arrange(ask(false, false, 0, overflow, shaped)),
                    "{overflow:?} shaped={shaped}"
                );
            }
        }
    }
}
