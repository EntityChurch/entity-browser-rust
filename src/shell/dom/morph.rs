//! **Redraw a window in place** (`B-270`): reconcile a freshly rendered tree into the
//! live one, so an element that did not change is the SAME element.
//!
//! A window used to be torn down and rebuilt on every change, so everything that
//! lived only on screen was lost unless somebody kept it: typing (`drafts`), focus
//! (`capture_focus`), scroll (`ScrollMarks`), an open `<details>`, a selection, an
//! open `<select>`. Each keeper was added after a complaint. Here the window
//! renders off-document as before and this module patches the live section to
//! match: same element where the kind matches, attributes and text updated,
//! children added, moved or removed. What did not change keeps its scroll, focus,
//! cursor, selection and disclosure with no keeper at all.
//!
//! ## Three rules a reader must know
//!
//! 1. **Which live element a fresh one becomes is `base::reconcile`'s** — by
//!    shape and key (`data-key`, else `id`); unkeyed ones by the longest run the
//!    two renders share; and of what is kept, only what is out of order moves.
//!    Its doc carries the rules; its tests, the cases.
//! 2. **Form state is a PROPERTY.** Once a person has touched a control, its
//!    `checked`/`value`/`selected` attribute no longer says what it shows, so those
//!    are set as properties. A focused text field's value is left alone — the
//!    person is typing in it — unless the render's own value moved since the
//!    last render, which is the model changing it (the Shell's history).
//! 3. **A `<details>`/`<dialog>` `open` is the person's.** A render that does not
//!    set it does not take it away; one that does, opens it.
//! 4. **A keyed element marked [`KEEP`] is left alone** — attributes, children
//!    and properties — when its live twin carries the mark too. It is for what
//!    the render cannot reproduce: a scanner's live camera, a body filled when a
//!    disclosure opens. The key is what makes it safe: the element only ever
//!    matches its own twin, so what it holds is never patched onto something
//!    else. Whatever changes what it should hold belongs in the key.
//!
//! ## What the render owes
//!
//! **Everything on screen that a person set must be something the render
//! reads.** The morph makes each element match its render, on redraws nobody
//! asked for, so a pick or an open menu held only by the DOM goes back to what
//! the render says: a pick read at submit time is a draft
//! (`components::tracked_select`, `text_input`), and what was opened is the
//! window's view state (`view_state`, `DomCtx::toggle_class`). What no render
//! can say goes in a [`KEEP`] container.
//!
//! ## What the caller owes
//!
//! Listeners were attached to the FRESH elements; `util::retarget_listeners`
//! moves each onto the live element its element became. A closure that
//! captured a fresh element by value still holds the discarded copy, so it
//! must read the element at event time (`event.current_target()`) or resolve it
//! with [`live`] — the only way for a timer or an async fill-in, which have no
//! event. That is the per-window audit the migration pays
//! (`WindowView::redraws_in_place`).
//!
//! ## And what catches a caller that did not
//!
//! Every discarded node is parked in a detached *graveyard* that one
//! `MutationObserver` watches from the moment the morph returns. Nothing
//! legitimate writes there again, so a record is a closure that wrote to an
//! element nobody can see: logged as [`DISCARDED_WRITE`], which the e2e gate
//! counts. It sees writes (text, attributes, children), not reads — a closure
//! that READS a discarded input is still the audit's to find. A listener left
//! on a discarded element (one inside a [`KEEP`] body) is [`DISCARDED_LISTENER`].
//!
//! ## And the net under what it replaced
//!
//! What the reconcile could not keep — a block that changed shape, a moved row —
//! is a new element, with no focus and no scroll. The section pass puts back the
//! focus and the scroll marks of those, and only those (`B-270`, 12-06 review).

use std::cell::RefCell;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, EventTarget, MutationObserver, MutationRecord, Node};

use crate::base::reconcile::{reconcile, Children};

/// The expando a discarded fresh element carries: the live element it became.
const LIVE: &str = "__morphLive"; // i18n-ignore — a property name

/// The log line a write to a discarded element produces. Grepped by the e2e gate.
pub const DISCARDED_WRITE: &str = "MORPH DISCARDED WRITE"; // i18n-ignore — a log marker

/// The log line a listener left on a discarded element produces
/// (`util::retarget_listeners`). Shares the gate's `MORPH DISCARDED` prefix.
pub const DISCARDED_LISTENER: &str = "MORPH DISCARDED LISTENER"; // i18n-ignore — a log marker

/// The attribute that marks a keyed element the morph leaves alone (rule 4).
pub const KEEP: &str = "data-morph-keep"; // i18n-ignore — an attribute name

/// The graveyard's attribute: which window's pass discarded what it holds.
const GRAVE_ATTR: &str = "data-morph-grave"; // i18n-ignore — an attribute name

/// The live element `el` became, if a morph discarded it; else `el` itself.
pub fn live(el: &Element) -> Element {
    js_sys::Reflect::get(el, &LIVE.into())
        .ok()
        .and_then(|v| v.dyn_into::<Element>().ok())
        .unwrap_or_else(|| el.clone())
}

/// The live target a listener on `fresh` belongs on, if a morph discarded `fresh`.
pub fn live_target(fresh: &EventTarget) -> Option<EventTarget> {
    js_sys::Reflect::get(fresh, &LIVE.into()).ok().and_then(|v| v.dyn_into::<EventTarget>().ok())
}

/// Make `live`'s children match `fresh`'s. `fresh` is emptied: each child is
/// either moved into `live` (new) or discarded (matched, and its live twin
/// patched). Which is which, and what moves, is `base::reconcile`'s.
/// `window` names the pass in a [`DISCARDED_WRITE`] line.
pub fn morph_children(live: &Element, fresh: &Element, window: &str) {
    let grave = crate::shell::dom::util::create_element("div");
    let _ = grave.set_attribute(GRAVE_ATTR, window);
    reconcile(&Dom { grave: &grave }, live.as_ref(), fresh.as_ref());
    watch_grave(&grave);
}

/// The DOM, as `base::reconcile` reads and rearranges it.
struct Dom<'a> {
    grave: &'a Element,
}

impl Children for Dom<'_> {
    type Node = Node;
    fn first_child(&self, parent: &Node) -> Option<Node> {
        parent.first_child()
    }
    fn next_sibling(&self, node: &Node) -> Option<Node> {
        node.next_sibling()
    }
    fn shape(&self, n: &Node) -> String {
        let Some(el) = n.dyn_ref::<Element>() else {
            return n.node_type().to_string();
        };
        let tag = el.tag_name();
        if tag == "INPUT" {
            // i18n-ignore — a tag name
            return format!("INPUT:{}", el.get_attribute("type").unwrap_or_default()); // i18n-ignore — a shape key
        }
        tag
    }
    fn key(&self, n: &Node) -> Option<String> {
        let el = n.dyn_ref::<Element>()?;
        el.get_attribute("data-key").or_else(|| el.get_attribute("id")).filter(|k| !k.is_empty())
    }
    fn insert_before(&self, parent: &Node, node: &Node, before: Option<&Node>) {
        let _ = parent.insert_before(node, before);
    }
    fn remove(&self, parent: &Node, node: &Node) {
        let _ = parent.remove_child(node);
    }
    fn matched(&self, live: &Node, fresh: &Node) {
        // Parked where the detector watches, then the live twin patched.
        let _ = self.grave.append_child(fresh);
        reconcile_node(live, fresh, self);
    }
}

fn reconcile_node(l: &Node, f: &Node, dom: &Dom<'_>) {
    let (Some(le), Some(fe)) = (l.dyn_ref::<Element>(), f.dyn_ref::<Element>()) else {
        if l.node_value() != f.node_value() {
            l.set_node_value(f.node_value().as_deref());
        }
        return;
    };
    let _ = js_sys::Reflect::set(f, &LIVE.into(), l);
    // Rule 4: kept as it is. The reconcile has already matched the keys.
    if le.has_attribute(KEEP) && fe.has_attribute(KEEP) && le.has_attribute("data-key") {
        return;
    }
    // Both read BEFORE the children move: what the previous render wrote, and
    // what this one wants. Once its options or its text have gone to the live
    // twin, a fresh `<select>` or `<textarea>` reads `""` (`B-270` slice 2b: the
    // Access Log's filter went blank and the Site Editor's body was wiped).
    let previous = rendered_value(le);
    let wanted = FormState::of(fe);
    sync_attributes(le, fe);
    reconcile(dom, l, f);
    sync_properties(le, &wanted, previous.as_deref());
}

/// The value a render wrote into a text field: an `<input>`'s `value` attribute,
/// a `<textarea>`'s text. A person typing changes neither.
fn rendered_value(e: &Element) -> Option<String> {
    match e.tag_name().as_str() {
        "INPUT" => e.get_attribute("value"), // i18n-ignore — a tag name
        "TEXTAREA" => e.text_content(),     // i18n-ignore — a tag name
        _ => None,
    }
}

fn sync_attributes(l: &Element, f: &Element) {
    let person_owns_open = matches!(l.tag_name().as_str(), "DETAILS" | "DIALOG"); // i18n-ignore — tag names
    let names = |e: &Element| -> Vec<String> { e.get_attribute_names().iter().filter_map(|n| n.as_string()).collect() };
    for name in names(f) {
        let value = f.get_attribute(&name).unwrap_or_default();
        if l.get_attribute(&name).as_deref() != Some(value.as_str()) {
            let _ = l.set_attribute(&name, &value);
        }
    }
    for name in names(l) {
        if !f.has_attribute(&name) && !(person_owns_open && name == "open") {
            let _ = l.remove_attribute(&name);
        }
    }
}

/// What a fresh form control wants shown, taken before its children move.
struct FormState {
    /// The value the render wrote ([`rendered_value`]).
    rendered: Option<String>,
    want: Want,
}

enum Want {
    Checked(bool),
    Value(String),
    Nothing,
}

impl FormState {
    fn of(f: &Element) -> Self {
        let want = if let Some(i) = f.dyn_ref::<web_sys::HtmlInputElement>() {
            match i.type_().as_str() {
                "checkbox" | "radio" => Want::Checked(i.checked()), // i18n-ignore — input types
                "file" => Want::Nothing, // i18n-ignore — an input type; a chosen file is the person's
                _ => Want::Value(i.value()),
            }
        } else if let Some(t) = f.dyn_ref::<web_sys::HtmlTextAreaElement>() {
            Want::Value(t.value())
        } else if let Some(s) = f.dyn_ref::<web_sys::HtmlSelectElement>() {
            Want::Value(s.value())
        } else {
            Want::Nothing
        };
        Self { rendered: rendered_value(f), want }
    }
}

fn sync_properties(l: &Element, fresh: &FormState, previous: Option<&str>) {
    let value = match &fresh.want {
        Want::Nothing => return,
        Want::Checked(c) => {
            if let Some(li) = l.dyn_ref::<web_sys::HtmlInputElement>() {
                if li.checked() != *c {
                    li.set_checked(*c);
                }
            }
            return;
        }
        Want::Value(v) => v,
    };
    if let Some(ls) = l.dyn_ref::<web_sys::HtmlSelectElement>() {
        // After the options were reconciled, so the value names one that exists.
        if ls.value() != *value {
            ls.set_value(value);
        }
        return;
    }
    let focused = crate::shell::dom::util::active_in(l).is_some_and(|a| a == *l);
    // A focused field is the person's — unless the render's own value MOVED since
    // the last render: then the model changed it (the Shell's history, a Tab
    // completion), and the model wins. A draft-tracked field renders what was
    // typed, so it never moves under the person.
    let model_moved = previous != fresh.rendered.as_deref();
    if focused && !model_moved {
        return;
    }
    if let Some(li) = l.dyn_ref::<web_sys::HtmlInputElement>() {
        if li.value() != *value {
            li.set_value(value);
        }
    } else if let Some(lt) = l.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        if lt.value() != *value {
            lt.set_value(value);
        }
    }
}

/// Start watching a pass's graveyard. Observed only after the morph is done, so
/// the morph's own moves are never recorded.
fn watch_grave(grave: &Element) {
    thread_local! {
        // One observer for the page's life, held here rather than leaked.
        static OBSERVER: RefCell<Option<(MutationObserver, Closure<dyn FnMut(js_sys::Array, MutationObserver)>)>> =
            const { RefCell::new(None) };
    }
    OBSERVER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let cb = Closure::<dyn FnMut(js_sys::Array, MutationObserver)>::new(|records: js_sys::Array, _| {
                for r in records.iter().filter_map(|r| r.dyn_into::<MutationRecord>().ok()) {
                    report_discarded_write(&r);
                }
            });
            let Ok(obs) = MutationObserver::new(cb.as_ref().unchecked_ref()) else { return };
            *slot = Some((obs, cb));
        }
        if let Some((obs, _)) = slot.as_ref() {
            let init = web_sys::MutationObserverInit::new();
            init.set_subtree(true);
            init.set_child_list(true);
            init.set_attributes(true);
            init.set_character_data(true);
            let _ = obs.observe_with_options(grave, &init);
        }
    });
}

fn report_discarded_write(r: &MutationRecord) {
    let Some(target) = r.target() else { return };
    let mut top = target.clone();
    while let Some(p) = top.parent_node() {
        top = p;
    }
    let window = top.dyn_ref::<Element>().and_then(|g| g.get_attribute(GRAVE_ATTR)).unwrap_or_default();
    let el = target.dyn_ref::<Element>().cloned().or_else(|| target.parent_element());
    let tag = el.as_ref().map(|e| e.tag_name()).unwrap_or_default();
    let field = el.as_ref().and_then(|e| e.get_attribute("data-field")).unwrap_or_default();
    tracing::warn!(
        window = %window,
        tag = %tag,
        field = %field,
        kind = %r.type_(),
        "{DISCARDED_WRITE}: a closure wrote to an element this window's redraw discarded; read it at event time or through `morph::live` (B-270)"
    );
}
