//! The window layout — the durable record of **where** the windows are.
//!
//! # The defect this closes (`B-37`)
//!
//! The window index records *which* windows exist and they come back on a
//! reload (`B-46`, `B-259`). *Where* they were did not: the desks, each desk's
//! parcel, who was in which slot, the desk in view and the window a
//! one-at-a-time surface was showing lived in `DomRenderer` struct fields and
//! died with the tab. So a person who built a layout in Desks and reloaded got
//! every window back, each placed by the insertion rule — **one window per
//! desk** — and their layout gone. Operator, 12-03: *"I do my layout. I get it
//! right … and then I reload and you revert to single page things for
//! everything … Why isn't it in the tree?"*
//!
//! It was held out of the tree for two reasons, and neither was about the data:
//!
//! 1. **A window id did not survive a reload**, so a layout keyed by one would
//!    have put the wrong windows in the slots. True until `B-259`: a restored
//!    window now re-opens onto its **recorded** id
//!    ([`crate::shell::windowing::window::WindowManager::reopen`]), so an id
//!    names the same window across a reload and this record can key by it.
//! 2. ⛔ **"Renderer-owned keeps the feature easy to rework."** A convenience
//!    of the people building it, accepted as a reason a person's work could be
//!    thrown away. It is not one. And the guide line it leaned on —
//!    *"arrangement is not [portable]"* (`GUIDE-ENTITY-WORKBENCH-APP` §4.2a) —
//!    says the layout stays out of the **cross-impl** schema, not out of the
//!    **tree**: the same guide's §8 says workspace layout state persists *"if
//!    multi-screen layout is meaningful across sessions."* It is.
//!
//! # What this is
//!
//! One entity, `app/entity-browser/window-layout`, at
//! `workspace/window-layout` on the **primary** peer — the window index's
//! sibling (`app_paths::window_layout_path`). Membership and arrangement, the
//! guide's two halves, side by side in the workspace they describe.
//!
//! ```text
//! desks         [ desk ]        bar order; desks[0] is the home desk
//!   id          uint            a desk's identity, never its position
//!   pinned      bool            made to stay (home, or `+`)
//!   shaped      bool            the parcel is the person's own work
//!   focus       uint            the slot the verbs act on
//!   parcel      parcel          "slot" | { presentation, weights, children }
//!   slots       [ uint | null ] one per slot, document order; a window id or empty
//! current       uint            the desk in view, by id
//! next_desk_id  uint            so a desk id is never reused, across reloads too
//! solo          "unset" | "backdrop" | uint   what a one-at-a-time surface shows
//! maximized     uint | null     the window maximized over a stacking layout
//! arranged_for  text | null     the named arrangement last applied (a TilePreset key)
//! ```
//!
//! ⭐ **App-internal type, and that is the guide's line, not a shortcut.**
//! *Which* windows exist is `app/state/window-index`, portable. *How they are
//! split* is this, ours: another implementation has no use for our parcels and
//! MUST NOT have to parse them.
//!
//! # How it is kept — the window index's pattern, exactly
//!
//! - **Written by a witness, not by the verbs.** Splits, resizes, moves, desk
//!   switches and arrangements happen in a dozen click handlers. A write in
//!   each is correct the day it lands and wrong the first time a thirteenth is
//!   added (AP44). Instead the app derives this record from the renderer every
//!   frame and writes on a **byte difference**
//!   (`EntityApp::sync_window_layout`) — nothing has to remember to save.
//! - **Read once at boot** ([`resolve_at_boot`]), and **adopted after the
//!   restore re-opens the windows**, before the next frame. The order is the
//!   whole correctness argument: `Desks::sync` takes a window that is not open
//!   out of its slot, so a layout adopted before its windows exist would be
//!   emptied by the first frame. [`WindowLayout::adopt`] keeps only what is
//!   open; a window that did not come back leaves an empty slot, which is a
//!   place a desk is allowed to have.
//! - **Strict on the way in.** Any field we cannot vouch for refuses the
//!   **whole** record ([`WindowLayout::from_entity`] → `None` →
//!   [`LayoutLoad::Malformed`]) and the windows are placed by the insertion
//!   rule as before. A half-applied layout is worse than none.
//!
//! # When it is NOT written
//!
//! [`writable`] decides, and there are two cases:
//!
//! - **Restore is off.** *Fresh slate* is a choice about this session, and the
//!   window index keeps the previous session's entries for when restore is
//!   turned back on. The layout holds the same way: this session's arrangement
//!   is not recorded over the one restore would bring back.
//! - **The read did not answer** (AP30 corollary (a)). Writing would replace a
//!   record we could not see with a default.
//!
//! # What this record deliberately does not hold
//!
//! - **The mode and the arrangement setting** — `settings/ui` on the **system**
//!   peer, a profile preference read every frame. A layout is a workspace fact;
//!   a mode is how you like to see any workspace (`app_paths`' WHICH PEER rule).
//! - **Sizes in the scrolling layouts** — `settings/window-sizes`, per size key.
//! - **The order windows appear in** — the window index's own row order, which
//!   is spawn order (`WindowManager::durable_index`).
//! - **Anything a renderer measures** — the parcel is fractions, so a layout
//!   made on one screen re-resolves on another, and on a narrow screen the
//!   forced scrolling column leaves the record untouched.
//!
//! [`B-37`, `B-44`, AP30, AP42, AP44, D16, `AUDIT-2026-12-03-d`,
//!  `REFERENCE-WINDOW-PLACEMENT` §1, `crate::shell::windowing::window_index`]

use ciborium::Value;
use entity_entity::Entity;

use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::desk::{Desk, DeskId};
use crate::shell::windowing::desks::Desks;
use crate::shell::windowing::parcel::{Parcel, Presentation};
use crate::shell::windowing::tiling::TilePreset;
use crate::shell::windowing::window::WindowId;
use crate::shell::windowing::windowing_mode::SoloFocus;

/// Entity type of the layout record. App-internal by the guide's §4.1.1 split;
/// checked on decode.
pub const LAYOUT_TYPE: &str = "app/entity-browser/window-layout";

const KEY_DESKS: &str = "desks";
const KEY_CURRENT: &str = "current";
const KEY_NEXT_DESK_ID: &str = "next_desk_id";
const KEY_SOLO: &str = "solo";
const KEY_ARRANGED_FOR: &str = "arranged_for";
const KEY_MAXIMIZED: &str = "maximized";
const KEY_ID: &str = "id";
const KEY_PINNED: &str = "pinned";
const KEY_SHAPED: &str = "shaped";
const KEY_FOCUS: &str = "focus";
const KEY_PARCEL: &str = "parcel";
const KEY_SLOTS: &str = "slots";
const KEY_PRESENTATION: &str = "presentation";
const KEY_WEIGHTS: &str = "weights";
const KEY_CHILDREN: &str = "children";
const SLOT: &str = "slot";
const SOLO_UNSET: &str = "unset";
const SOLO_BACKDROP: &str = "backdrop";

/// Where the windows are: everything the renderer knows about placement that a
/// person would notice losing. See the module docs for the encoded shape.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowLayout {
    pub desks: Desks,
    pub solo: SoloFocus,
    /// The named arrangement last applied to a parcelled surface — `None` when
    /// the session was last outside one. Recorded so arriving back from a reload
    /// is not mistaken for *arriving in the layout*, which in a bench mode
    /// re-lays the desk (`desks::should_arrange`) and would shuffle the slots
    /// this record just put back.
    pub arranged_for: Option<TilePreset>,
    /// The window maximized over a stacking layout (`EntityApp::maximized_window`).
    /// ⚠ A startup surface configured to boot maximized takes precedence: it
    /// is applied first, and adoption does not replace a maximize already set.
    pub maximized: Option<WindowId>,
}

impl Default for WindowLayout {
    /// A fresh surface: one home desk, nothing chosen. What a new profile has,
    /// and what *Reset window layout* returns to (`B-44`).
    fn default() -> Self {
        WindowLayout { desks: Desks::new(), solo: SoloFocus::Unset, arranged_for: None, maximized: None }
    }
}

impl WindowLayout {
    /// Bring a recorded layout into a session whose windows are `open`.
    ///
    /// A window the record names that is not open leaves its slot — the slot
    /// stays — and a one-at-a-time surface showing one falls back to choosing.
    /// Windows that are open and not in the record are not placed here: the
    /// next frame's `Desks::sync` gives them a place by the ordinary rule, the
    /// same as any window that opens.
    pub fn adopt(mut self, open: &[WindowId]) -> WindowLayout {
        self.desks.keep_only(open);
        if let SoloFocus::Window(w) = self.solo {
            if !open.contains(&w) {
                self.solo = SoloFocus::Unset;
            }
        }
        self.maximized = self.maximized.filter(|w| open.contains(w));
        self
    }

    pub fn to_entity(&self) -> Entity {
        let desks: Vec<Value> = self.desks.desks().iter().map(encode_desk).collect();
        let solo = match self.solo {
            SoloFocus::Unset => Value::Text(SOLO_UNSET.into()),
            SoloFocus::Backdrop => Value::Text(SOLO_BACKDROP.into()),
            SoloFocus::Window(w) => Value::Integer(w.into()),
        };
        let arranged_for = match self.arranged_for {
            Some(p) => Value::Text(p.key().into()),
            None => Value::Null,
        };
        let current = self.desks.current().id();
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text(KEY_DESKS.into()), Value::Array(desks)),
            (Value::Text(KEY_CURRENT.into()), Value::Integer(current.into())),
            (Value::Text(KEY_NEXT_DESK_ID.into()), Value::Integer(self.desks.next_id().into())),
            (Value::Text(KEY_SOLO.into()), solo),
            (Value::Text(KEY_ARRANGED_FOR.into()), arranged_for),
            (
                Value::Text(KEY_MAXIMIZED.into()),
                self.maximized.map_or(Value::Null, |w| Value::Integer(w.into())),
            ),
        ]));
        Entity::new(LAYOUT_TYPE, data).expect("window layout entity is well-formed")
    }

    /// Decode, returning `None` for anything we cannot vouch for: the wrong
    /// type, unreadable bytes, a missing or mistyped field, or parts that break
    /// a desk's invariants ([`Desk::from_parts`], [`Desks::from_parts`]).
    /// **Unknown keys are ignored**, so a later build may add a field without
    /// this one refusing the record.
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        if entity.entity_type != LAYOUT_TYPE {
            return None;
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let map = value.as_map()?;
        let desks = field(map, KEY_DESKS)?.as_array()?;
        let desks: Vec<Desk> = desks.iter().map(decode_desk).collect::<Option<_>>()?;
        let current = uint::<DeskId>(field(map, KEY_CURRENT)?)?;
        let next_id = uint::<DeskId>(field(map, KEY_NEXT_DESK_ID)?)?;
        let desks = Desks::from_parts(desks, current, next_id)?;
        let solo = match field(map, KEY_SOLO)? {
            Value::Text(t) if t == SOLO_UNSET => SoloFocus::Unset,
            Value::Text(t) if t == SOLO_BACKDROP => SoloFocus::Backdrop,
            v => SoloFocus::Window(uint::<WindowId>(v)?),
        };
        let arranged_for = match field(map, KEY_ARRANGED_FOR)? {
            Value::Null => None,
            // ⚠ Strict, unlike `TilePreset::from_key`'s default: an unknown
            // key here would put back an arrangement the person never applied.
            Value::Text(t) => Some(*TilePreset::ALL.iter().find(|p| p.key() == t)?),
            _ => return None,
        };
        let maximized = match field(map, KEY_MAXIMIZED)? {
            Value::Null => None,
            v => Some(uint::<WindowId>(v)?),
        };
        Some(WindowLayout { desks, solo, arranged_for, maximized })
    }
}

fn field<'a>(map: &'a [(Value, Value)], key: &str) -> Option<&'a Value> {
    map.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v)
}

fn uint<T: TryFrom<u64>>(v: &Value) -> Option<T> {
    let i: u64 = v.as_integer()?.try_into().ok()?;
    T::try_from(i).ok()
}

fn presentation_key(p: Presentation) -> &'static str {
    match p {
        Presentation::Row => "row",
        Presentation::Column => "column",
    }
}

fn encode_parcel(p: &Parcel) -> Value {
    match p {
        Parcel::Slot => Value::Text(SLOT.into()),
        Parcel::Split { presentation, weights, children } => Value::Map(vec![
            (Value::Text(KEY_PRESENTATION.into()), Value::Text(presentation_key(*presentation).into())),
            (Value::Text(KEY_WEIGHTS.into()), Value::Array(weights.iter().map(|w| Value::Float(*w)).collect())),
            (Value::Text(KEY_CHILDREN.into()), Value::Array(children.iter().map(encode_parcel).collect())),
        ]),
    }
}

/// Depth is bounded here as well as by [`Parcel::is_well_formed`]: that check
/// runs on a parcel already built, and building one from a hostile record is
/// the recursion it would be too late to stop.
fn decode_parcel(v: &Value, depth: usize) -> Option<Parcel> {
    if depth > Parcel::MAX_DEPTH {
        return None;
    }
    match v {
        Value::Text(t) if t == SLOT => Some(Parcel::Slot),
        Value::Map(m) => {
            let presentation = match field(m, KEY_PRESENTATION)?.as_text()? {
                "row" => Presentation::Row,
                "column" => Presentation::Column,
                _ => return None,
            };
            let weights = field(m, KEY_WEIGHTS)?
                .as_array()?
                .iter()
                .map(|w| match w {
                    Value::Float(f) => Some(*f),
                    // ECF writes a whole-number float as a float, but a weight
                    // is a number first: accept an integer another writer chose.
                    Value::Integer(i) => i64::try_from(*i).ok().map(|i| i as f64),
                    _ => None,
                })
                .collect::<Option<Vec<f64>>>()?;
            let children = field(m, KEY_CHILDREN)?
                .as_array()?
                .iter()
                .map(|c| decode_parcel(c, depth + 1))
                .collect::<Option<Vec<Parcel>>>()?;
            Some(Parcel::split(presentation, weights, children))
        }
        _ => None,
    }
}

fn encode_desk(d: &Desk) -> Value {
    let slots = d
        .slots()
        .iter()
        .map(|s| match s {
            Some(w) => Value::Integer((*w).into()),
            None => Value::Null,
        })
        .collect();
    Value::Map(vec![
        (Value::Text(KEY_ID.into()), Value::Integer(d.id().into())),
        (Value::Text(KEY_PINNED.into()), Value::Bool(d.pinned())),
        (Value::Text(KEY_SHAPED.into()), Value::Bool(d.shaped())),
        (Value::Text(KEY_FOCUS.into()), Value::Integer((d.focus() as u64).into())),
        (Value::Text(KEY_PARCEL.into()), encode_parcel(d.parcel())),
        (Value::Text(KEY_SLOTS.into()), Value::Array(slots)),
    ])
}

fn decode_desk(v: &Value) -> Option<Desk> {
    let m = v.as_map()?;
    let slots = field(m, KEY_SLOTS)?
        .as_array()?
        .iter()
        .map(|s| match s {
            Value::Null => Some(None),
            v => uint::<WindowId>(v).map(Some),
        })
        .collect::<Option<Vec<Option<WindowId>>>>()?;
    Desk::from_parts(
        uint::<DeskId>(field(m, KEY_ID)?)?,
        field(m, KEY_PINNED)?.as_bool()?,
        field(m, KEY_SHAPED)?.as_bool()?,
        decode_parcel(field(m, KEY_PARCEL)?, 0)?,
        slots,
        uint::<usize>(field(m, KEY_FOCUS)?)?,
    )
}

/// How the boot-time read resolved — the window index's four words, for the
/// same reason: *there is none* and *there is one we cannot read* differ in
/// what may be written over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutLoad {
    /// Read and decoded; adopted once the windows are back.
    Restored,
    /// The tree answered and holds no record — a first boot, or the first since
    /// this shipped. Windows are placed by the insertion rule, as before.
    NoRecord,
    /// A record is there and we cannot vouch for it. Not adopted; the session's
    /// own layout replaces it, which is the repair.
    Malformed,
    /// The read failed. Not adopted, and **not written over** ([`writable`]).
    Unheard,
}

impl LayoutLoad {
    pub fn label(self) -> &'static str {
        match self {
            LayoutLoad::Restored => "restored",
            LayoutLoad::NoRecord => "no-record",
            LayoutLoad::Malformed => "malformed",
            LayoutLoad::Unheard => "unheard",
        }
    }
}

/// May this session write its layout over the record? See the module docs'
/// *When it is NOT written*: only when restore is on, and only over a record
/// the read could answer for.
pub fn writable(outcome: LayoutLoad, restore_enabled: bool) -> bool {
    restore_enabled && outcome != LayoutLoad::Unheard
}

/// Read the record at boot. Reports its own line (D13), whatever happened.
pub async fn resolve_at_boot(peers: &Peers, peer_id: &str, app_id: &str) -> (Option<WindowLayout>, LayoutLoad) {
    let path = crate::app_paths::window_layout_path(app_id, peer_id);
    let (layout, outcome) = match peers.get_entity_async(peer_id, &path).await {
        Ok(Some(entity)) => match WindowLayout::from_entity(&entity) {
            Some(layout) => (Some(layout), LayoutLoad::Restored),
            None => {
                tracing::warn!(
                    path = %path,
                    entity_type = %entity.entity_type,
                    "window layout is present but undecodable — windows will be placed by the \
                     insertion rule, and this session's layout will replace it"
                );
                (None, LayoutLoad::Malformed)
            }
        },
        Ok(None) => (None, LayoutLoad::NoRecord),
        Err(e) => {
            tracing::warn!(path = %path, error = %e, "window layout read failed — not adopting it, and not writing over it");
            (None, LayoutLoad::Unheard)
        }
    };
    tracing::info!(
        path = %path,
        outcome = outcome.label(),
        desks = layout.as_ref().map_or(0, |l| l.desks.desks().len()),
        "window layout: boot read"
    );
    (layout, outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::windowing::desk::{MinTile, Surface};
    use crate::shell::windowing::desks::{Insertion, Policy};
    use crate::shell::windowing::parcel::Dir;
    use crate::shell::windowing::windowing_mode::Overflow;

    fn desks_policy() -> Policy {
        Policy {
            insertion: Insertion::FillSlots,
            overflow: Overflow::Desk,
            surface: Surface { w: 1600.0, h: 900.0 },
            min: MinTile::DEFAULT,
        }
    }

    /// The operator's case, built the way a person builds it: a home desk split
    /// three ways and resized by hand, a second desk made with `+` holding one
    /// window, and the view on the home desk.
    fn a_built_layout() -> (WindowLayout, Vec<WindowId>) {
        let open: Vec<WindowId> = vec![3, 7, 9, 12];
        let mut d = Desks::new();
        d.current_mut().split(0, Dir::Right);
        d.current_mut().split(1, Dir::Down);
        let boundary = d.current().parcel().boundaries()[0].clone();
        assert!(d.current_mut().resize(&boundary.path, boundary.edge, 0.62));
        d.current_mut().put(0, 3);
        d.current_mut().put(1, 7);
        d.current_mut().put(2, 9);
        d.add();
        d.current_mut().put(0, 12);
        d.show(0);
        d.sync(&open, None, desks_policy());
        let layout = WindowLayout {
            desks: d,
            solo: SoloFocus::Window(7),
            arranged_for: Some(TilePreset::MainLeft),
            maximized: Some(9),
        };
        (layout, open)
    }

    #[test]
    fn a_layout_comes_back_exactly_as_it_was_written() {
        let (layout, _) = a_built_layout();
        let back = WindowLayout::from_entity(&layout.to_entity()).expect("decodes");
        assert_eq!(back, layout, "desks, parcels, weights, slots, focus, current desk, solo and arrangement");
        assert_eq!(back.desks.desks().len(), 2);
        assert!(back.desks.current().shaped(), "the hand-made split is still the person's");
    }

    #[test]
    fn the_bytes_are_stable_so_the_witness_writes_only_on_a_change() {
        let (layout, _) = a_built_layout();
        assert_eq!(layout.to_entity().data, layout.clone().to_entity().data);
        let mut moved = layout.clone();
        moved.desks.show(1);
        assert_ne!(moved.to_entity().data, layout.to_entity().data, "switching desks is a change");
    }

    /// ⭐ The ordering argument in the module docs, as a gate: adopting the
    /// record and then running the frame's `sync` keeps every window where it
    /// was — the frame does not re-place them one per desk.
    #[test]
    fn an_adopted_layout_survives_the_first_frame() {
        let (layout, open) = a_built_layout();
        let mut adopted = WindowLayout::from_entity(&layout.to_entity()).unwrap().adopt(&open);
        let before = adopted.desks.clone();
        adopted.desks.sync(&open, None, desks_policy());
        assert_eq!(adopted.desks, before, "the first frame moved a window the record had placed");
        assert_eq!(adopted.desks.desk_of(12), Some(adopted.desks.desks()[1].id()));
    }

    #[test]
    fn a_window_that_did_not_come_back_leaves_its_slot_and_the_shape_stays() {
        let (layout, _) = a_built_layout();
        let open = vec![3, 9, 12]; // 7 was not restored
        let adopted = layout.adopt(&open);
        let home = &adopted.desks.desks()[0];
        assert_eq!(home.slots(), &[Some(3), None, Some(9)]);
        assert_eq!(home.parcel().slot_count(), 3, "the place is kept, not collapsed");
        assert_eq!(adopted.solo, SoloFocus::Unset, "solo was showing the window that did not come back");
        assert_eq!(adopted.maximized, Some(9), "a maximize on a window that came back stays");
        assert_eq!(WindowLayout { maximized: Some(7), ..adopted }.adopt(&open).maximized, None, "and one that did not, goes");
    }

    #[test]
    fn a_window_opened_after_adoption_is_placed_by_the_ordinary_rule() {
        let (layout, mut open) = a_built_layout();
        let mut adopted = layout.adopt(&open);
        open.push(20);
        adopted.desks.sync(&open, Some(20), desks_policy());
        assert!(adopted.desks.desk_of(20).is_some(), "a new window still gets a place");
        assert_eq!(adopted.desks.desk_of(3), Some(adopted.desks.desks()[0].id()), "and nothing else moved");
    }

    #[test]
    fn a_fresh_layout_is_one_home_desk_and_round_trips() {
        let fresh = WindowLayout::default();
        assert_eq!(WindowLayout::from_entity(&fresh.to_entity()), Some(fresh.clone()));
        assert_eq!(fresh.desks.desks().len(), 1);
    }

    fn with_map(layout: &WindowLayout, edit: impl FnOnce(&mut Vec<(Value, Value)>)) -> Entity {
        let entity = layout.to_entity();
        let mut v: Value = ciborium::from_reader(entity.data.as_slice()).unwrap();
        if let Value::Map(m) = &mut v {
            edit(m);
        }
        Entity::new(LAYOUT_TYPE, entity_ecf::to_ecf(&v)).unwrap()
    }

    fn set(m: &mut Vec<(Value, Value)>, key: &str, v: Value) {
        for (k, val) in m.iter_mut() {
            if k.as_text() == Some(key) {
                *val = v;
                return;
            }
        }
        m.push((Value::Text(key.into()), v));
    }

    /// Every refusal is the whole record — a partial layout is not adopted.
    #[test]
    fn anything_we_cannot_vouch_for_refuses_the_whole_record() {
        let (layout, _) = a_built_layout();
        let wrong_type = Entity::new("app/state/window-index", layout.to_entity().data).unwrap();
        assert_eq!(WindowLayout::from_entity(&wrong_type), None, "wrong entity type");
        for (what, entity) in [
            ("a current desk that does not exist", with_map(&layout, |m| set(m, KEY_CURRENT, Value::Integer(99.into())))),
            ("a desk id at or above next_desk_id", with_map(&layout, |m| set(m, KEY_NEXT_DESK_ID, Value::Integer(1.into())))),
            ("an unknown solo word", with_map(&layout, |m| set(m, KEY_SOLO, Value::Text("maybe".into())))),
            ("an unknown arrangement", with_map(&layout, |m| set(m, KEY_ARRANGED_FOR, Value::Text("spiral".into())))),
            ("no desks at all", with_map(&layout, |m| set(m, KEY_DESKS, Value::Array(vec![])))),
            ("a missing field", with_map(&layout, |m| m.retain(|(k, _)| k.as_text() != Some(KEY_SOLO)))),
        ] {
            assert_eq!(WindowLayout::from_entity(&entity), None, "{what} was accepted");
        }
    }

    #[test]
    fn a_desk_that_breaks_its_invariants_is_refused() {
        let slot = || Value::Text(SLOT.into());
        let desk = |parcel: Value, slots: Vec<Value>, focus: u64| {
            Value::Map(vec![
                (Value::Text(KEY_ID.into()), Value::Integer(1.into())),
                (Value::Text(KEY_PINNED.into()), Value::Bool(true)),
                (Value::Text(KEY_SHAPED.into()), Value::Bool(true)),
                (Value::Text(KEY_FOCUS.into()), Value::Integer(focus.into())),
                (Value::Text(KEY_PARCEL.into()), parcel),
                (Value::Text(KEY_SLOTS.into()), Value::Array(slots)),
            ])
        };
        let split = |weights: Vec<Value>, n: usize| {
            Value::Map(vec![
                (Value::Text(KEY_PRESENTATION.into()), Value::Text("row".into())),
                (Value::Text(KEY_WEIGHTS.into()), Value::Array(weights)),
                (Value::Text(KEY_CHILDREN.into()), Value::Array((0..n).map(|_| slot()).collect())),
            ])
        };
        let w = |f: f64| Value::Float(f);
        let id = |i: u64| Value::Integer(i.into());
        for (what, d) in [
            ("more slots than the parcel has", desk(slot(), vec![Value::Null, Value::Null], 0)),
            ("a focus past the last slot", desk(slot(), vec![Value::Null], 1)),
            ("one window in two slots", desk(split(vec![w(1.0), w(1.0)], 2), vec![id(4), id(4)], 0)),
            ("a weight per child, short", desk(split(vec![w(1.0)], 2), vec![Value::Null, Value::Null], 0)),
            ("a zero weight", desk(split(vec![w(0.0), w(1.0)], 2), vec![Value::Null, Value::Null], 0)),
            ("a split with no children", desk(split(vec![], 0), vec![], 0)),
        ] {
            assert_eq!(decode_desk(&d), None, "{what} was accepted");
        }
        assert!(decode_desk(&desk(split(vec![w(1.0), Value::Integer(2.into())], 2), vec![id(4), Value::Null], 0)).is_some(),
            "an integer weight is still a weight");
    }

    #[test]
    fn a_parcel_deeper_than_the_bound_is_refused_without_recursing_through_it() {
        let mut v = Value::Text(SLOT.into());
        for _ in 0..(Parcel::MAX_DEPTH + 5) {
            v = Value::Map(vec![
                (Value::Text(KEY_PRESENTATION.into()), Value::Text("row".into())),
                (Value::Text(KEY_WEIGHTS.into()), Value::Array(vec![Value::Float(1.0)])),
                (Value::Text(KEY_CHILDREN.into()), Value::Array(vec![v])),
            ]);
        }
        assert_eq!(decode_parcel(&v, 0), None);
    }

    #[test]
    fn a_later_builds_extra_field_does_not_refuse_the_record() {
        let (layout, _) = a_built_layout();
        let entity = with_map(&layout, |m| set(m, "named_desks", Value::Array(vec![])));
        assert_eq!(WindowLayout::from_entity(&entity), Some(layout));
    }

    #[test]
    fn the_record_is_written_only_when_restore_is_on_and_the_read_answered() {
        for outcome in [LayoutLoad::Restored, LayoutLoad::NoRecord, LayoutLoad::Malformed] {
            assert!(writable(outcome, true), "{} with restore on", outcome.label());
            assert!(!writable(outcome, false), "{} with restore off: fresh slate holds the record", outcome.label());
        }
        assert!(!writable(LayoutLoad::Unheard, true), "a read that did not answer is never written over");
    }
}
