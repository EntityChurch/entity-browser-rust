//! **The windowing model** (plan §3b Q4): what a window is (`window`, its size, index and order), the
//! roster of window types (`window_registry`), how a window's state comes back (`window_hydration`),
//! and the desk it sits on — slots and who is in them (`parcel`, `desk`, `desks`, `tiling`,
//! `windowing_mode`, `roster`), with selection and the tree click. No DOM here: a window's render
//! is `dom/`, its model `views/`.

// The one road from a window to a verb (`tools/window-logic-lint.py`).
pub mod act;
pub mod roster;
pub mod selection;
pub mod selection_source;
pub mod tree_click;
pub mod window;
pub mod window_hydration;
pub mod window_index;
// Where a new window appears, and the ONE sequence every surface that lists
// windows reads. Pure; it exists because five surfaces disagreed (G2).
pub mod window_order;
pub mod window_registry;
pub mod window_size;
// A window's state in the tree, typed: render read, seed, watch, and every write a `Peers::rewrite`.
pub mod window_state;
pub mod windowing_mode;
// The tiled arrangement's pure half — `windowing_mode` decides WHICH
// arrangement, this decides what one looks like. Both native-tested; nothing in
// either touches the DOM.
pub mod tiling;
// …and the general case underneath it: a desk divided into SLOTS, which exist
// whether or not a window is in one. `tiling` generates parcels; this places
// them. DESIGN-2026-10-26-b.
pub mod parcel;
// The occupancy half: WHICH window is in which slot, and the verbs that shape
// one desk. `parcel` is geometry and cannot tell an occupied slot from an empty
// one — deliberately. DESIGN-2026-10-26-b §5.3.
pub mod desk;
// …and the collection: several desks, and THE one decision about where a new
// window goes (fill a slot · divide one · overflow). That rule replaced a
// per-frame generator plus a hidden `authored` bit, which is B-40's fix — the
// deletion of a mode rather than a label for it. DESIGN-2026-10-26-b §5.5.
pub mod desks;
// …and the durable record of all of it: WHERE the windows are, in the tree beside
// the index of WHICH windows exist. Written by a witness, read once at boot,
// adopted after the restore (B-37, AUDIT-2026-12-03-d).
pub mod shell_choices;
pub mod window_layout;
