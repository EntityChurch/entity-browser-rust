#!/usr/bin/env python3
"""`make new-window NAME=<snake_name> [TITLE="Title Case"]` — a new window in the safe shape.

PLAN-2026-11-20-a §5c, *for a new window*: "No scaffold: DEVELOPER-GUIDE's skeleton is copied by
hand. A `make new-window NAME=` that writes the pair, the registration and a census-passing state
wrapper would make the safe shape the default one."

Writes, and registers:
  src/shell/views/<name>/mod.rs    the window: a WindowId, a peer id and a WindowWatch, nothing else
  src/shell/views/<name>/model.rs  its state, a `StateRecord` behind `WindowState` (the tree is the state;
                                   every write a `Peers::rewrite`), with a round-trip gate
  src/shell/dom/<name>.rs          the renderer, from `components` atoms and `t(key)` only
  + `pub mod` in views/mod.rs and dom/mod.rs, the type in `standard_window_types`, the title in the
    i18n catalog, and the window's row in the hydration census (`Care::ReReads("render_dom")`: it
    keeps nothing, so it re-reads every render).

What it does NOT do: translate the title (the i18n gates say what they want), or decide the window's
scope — it is `WindowScope::Peer`; change it if the window is about the system peer.

`--check` regenerates nothing: it verifies the anchors this script edits still exist, so a refactor
that moves one fails `make lint` instead of the next person to run the scaffold.
`make new-window-check` is the full proof: scaffold a probe into a throwaway worktree and run
`make test`, `make lint` and `make wasm` there.
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# (file, anchor line the insertion goes BEFORE, what is inserted). Every anchor must exist exactly once.
ANCHORS = {
    "views_mod": ("src/shell/views/mod.rs", "pub mod theme_editor;\n"),
    "dom_mod": ("src/shell/dom/mod.rs", "pub mod theme_editor;\n"),
    "registry_use": ("src/shell/windowing/window_registry.rs", "    theme_editor::ThemeEditorWindow,\n"),
    "registry_list": ("src/shell/windowing/window_registry.rs", "        ThemeEditorWindow::window_type(),\n"),
    "i18n": ("src/base/i18n.rs", '    ("window.theme_editor", Message::Simple("Theme Editor")),\n'),
    "census": ("tests/window_hydration_census.rs", '    ("theme_editor", Care::ReReads("read_state")),\n'),
    # Every window in exactly one menu group (`window_groups`); a new one goes in System, beside the
    # Theme Editor. Move it if it belongs in Apps & Content.
    "group": ("src/shell/windowing/window_registry.rs", '                "Theme Editor",\n'),
}

# The roster count is pinned (`roster_is_twentyfive_and_settings_is_system_scoped`), so adding a
# window is a visible decision. Running the scaffold IS that decision; it bumps the count and says why.
ROSTER = re.compile(r'( *)assert_eq!\(meta\.len\(\), (\d+), "the standard roster is \d+ windows"\);\n')
ROSTER_FILE = "src/shell/windowing/window_registry.rs"


def read(rel):
    with open(os.path.join(ROOT, rel)) as f:
        return f.read()


def write(rel, text):
    path = os.path.join(ROOT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def check_anchors():
    bad = []
    for key, (rel, anchor) in ANCHORS.items():
        n = read(rel).count(anchor)
        if n != 1:
            bad.append(f"{key}: {rel} holds the anchor {anchor.strip()!r} {n} times (want 1)")
    if len(ROSTER.findall(read(ROSTER_FILE))) != 1:
        bad.append(f"roster: {ROSTER_FILE} no longer pins the roster count the way ROSTER expects")
    return bad


def camel(name):
    return "".join(p.capitalize() for p in name.split("_"))


MOD_RS = '''//! {title} — scaffolded by `make new-window` (`tools/new-window.py`).
//!
//! The window holds its id, its peer and its watch. Its state is in the tree, at
//! [`model::state`], and every change is a read-modify-write over it (`WindowState::update`).
//!
//! A verb this window offers (anything that changes the person's data or reaches a peer) is NOT
//! written here: it is `async fn(&DispatchHandle, …) -> Result<…>` in the package that owns the
//! data, guards inside, and this window calls it with `crate::shell::windowing::act::act`.
//! `tools/window-logic-lint.py` fails a window that spawns, dispatches or writes for itself.

pub mod model;

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::action::Action;
use crate::shell::windowing::window::{{WindowId, WindowType, WindowView}};

pub struct {camel}Window {{
    window_id: WindowId,
    peer_id: String,
    watch: WindowWatch,
}}

impl {camel}Window {{
    pub fn window_type() -> WindowType {{
        WindowType {{
            name: "{title}", // i18n-ignore — identity key; display via window.{name}
            scope: crate::shell::windowing::window::WindowScope::Peer,
            create: |id, peer_id, pm| {{
                let mut window = {camel}Window {{ window_id: id, peer_id: peer_id.to_string(), watch: WindowWatch::new() }};
                model::state(&window.peer_id, id).watch(pm, &mut window.watch);
                Box::new(window)
            }},
        }}
    }}
}}

impl WindowView for {camel}Window {{
    fn title(&self) -> String {{
        crate::i18n::window_title("{title}") // i18n-ignore — lookup key, resolves via catalog
    }}

    fn type_name(&self) -> &'static str {{
        "{title}" // i18n-ignore — identity key
    }}

    fn peer_id(&self) -> &str {{
        &self.peer_id
    }}

    fn watch(&self) -> &WindowWatch {{
        &self.watch
    }}

    fn handle_action(&mut self, action: &Action, peers: &Peers) {{
        let Action::WindowEvent {{ window_id, event, .. }} = action else {{ return }};
        if *window_id != self.window_id {{
            return;
        }}
        if event == model::EVENT_COUNT {{
            model::state(&self.peer_id, self.window_id).update(peers, |s| s.count += 1);
        }}
    }}

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::util::DomCtx) {{
        let state = model::state(&self.peer_id, self.window_id).read_or_default(peers);
        crate::shell::dom::{name}::render(container, &state, ctx);
    }}
}}
'''

MODEL_RS = '''//! {title}'s state: one record in the tree, at this window's state path.

use entity_entity::Entity;

use crate::shell::windowing::window::WindowId;
use crate::shell::windowing::window_state::{{StateRecord, WindowState}};

/// The AP42 discriminator: unique to this window's state.
pub const STATE_TYPE: &str = "app/state/{name}";

/// The window event that bumps [`{camel}State::count`].
pub const EVENT_COUNT: &str = "count";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct {camel}State {{
    pub count: u64,
}}

impl StateRecord for {camel}State {{
    const ENTITY_TYPE: &'static str = STATE_TYPE;

    fn to_entity(&self) -> Entity {{
        let data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {{
            "count" => ciborium::Value::Integer(self.count.into())
        }});
        Entity::new(STATE_TYPE, data).unwrap()
    }}

    fn from_entity(entity: &Entity) -> Option<Self> {{
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let mut state = Self::default();
        for (k, v) in value.as_map()? {{
            if k.as_text() == Some("count") {{
                state.count = v.as_integer().and_then(|n| u64::try_from(n).ok())?;
            }}
        }}
        Some(state)
    }}
}}

/// This window's state in the tree.
pub fn state(peer_id: &str, window_id: WindowId) -> WindowState<{camel}State> {{
    WindowState::for_window(peer_id, window_id)
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn the_state_round_trips() {{
        let s = {camel}State {{ count: 3 }};
        assert_eq!({camel}State::from_entity(&s.to_entity()), Some(s));
    }}

    #[tokio::test]
    async fn an_event_counts_in_the_tree() {{
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        state(&me, 1).update(&peers, |s| s.count += 1);
        for _ in 0..200 {{
            if state(&me, 1).read(&peers).is_some() {{
                break;
            }}
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }}
        assert_eq!(state(&me, 1).read(&peers), Some({camel}State {{ count: 1 }}));
    }}
}}
'''

DOM_RS = '''//! {title} DOM renderer — a pure consumer of the window's state, built from `components` atoms.

use web_sys::Element;

use crate::shell::dom::components::{{self, ButtonKind}};
use crate::shell::dom::theme;
use crate::shell::dom::util::{{self, DomCtx}};
use crate::shell::views::{name}::model::{{{camel}State, EVENT_COUNT}};

pub fn render(container: &Element, state: &{camel}State, ctx: &DomCtx) {{
    util::clear_children(container);
    let wrapper = util::create_element("div");
    wrapper.set_attribute("style", theme::SECTION).ok();

    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::HEADING).ok();
    util::set_text(&h2, &crate::i18n::t("window.{name}", &[]));
    util::append(&wrapper, &h2);

    let count = util::create_element("p");
    util::set_text(&count, &state.count.to_string());
    util::append(&wrapper, &count);

    let label = crate::i18n::t("window.{name}", &[]);
    util::append(&wrapper, &components::button(ctx, &label, ButtonKind::Primary, EVENT_COUNT));
    util::append(container, &wrapper);
}}
'''


def insert_before(rel, anchor, text):
    s = read(rel)
    assert s.count(anchor) == 1, f"{rel}: anchor {anchor.strip()!r}"
    write(rel, s.replace(anchor, text + anchor, 1))


def stand_in_translations(name, title):
    """`make new-window-check` only, in its throwaway worktree: the English title in every overlay,
    and the drift baseline regenerated, so the probe is held to every other gate. A real window's
    title is TRANSLATED by its author; the i18n gates name what is owed."""
    import json
    loc = os.path.join(ROOT, "locales")
    for f in sorted(os.listdir(loc)):
        if f.endswith(".json"):
            path = os.path.join(loc, f)
            with open(path) as fh:
                d = json.load(fh)
            d[f"window.{name}"] = title
            with open(path, "w") as fh:
                json.dump(d, fh, ensure_ascii=False, indent=2, sort_keys=True)
                fh.write("\n")
    # The stand-in is English in every overlay, which is exactly what the untranslated gate exists to
    # refuse: say so, in the throwaway copy only.
    unt = read("tools/i18n_untranslated_check.py")
    anchor = "ALLOWLIST: dict[str, str] = {\n"
    assert anchor in unt, "i18n_untranslated_check.py's ALLOWLIST moved"
    write("tools/i18n_untranslated_check.py",
          unt.replace(anchor, anchor + f'    "window.{name}": "new-window-check stand-in (a throwaway copy)",\n', 1))
    os.system(f"cd {ROOT} && python3 tools/i18n_drift_check.py --write >/dev/null")


def main(argv):
    if "--stand-in-translations" in argv:
        args = dict(a.split("=", 1) for a in argv if "=" in a)
        name = args["NAME"]
        stand_in_translations(name, args.get("TITLE") or " ".join(p.capitalize() for p in name.split("_")))
        return 0
    if "--check" in argv:
        bad = check_anchors()
        if bad:
            print("new-window: FAIL — the scaffold's anchors moved; update ANCHORS in tools/new-window.py:")
            for b in bad:
                print("   " + b)
            return 1
        print(f"new-window: OK — {len(ANCHORS)} anchors and the roster pin, each exactly once")
        return 0
    args = dict(a.split("=", 1) for a in argv if "=" in a)
    name = args.get("NAME", "").strip()
    if not re.fullmatch(r"[a-z][a-z0-9_]*", name):
        print("usage: make new-window NAME=<snake_case> [TITLE=\"Title Case\"]")
        return 2
    title = args.get("TITLE", "").strip() or " ".join(p.capitalize() for p in name.split("_"))
    for taken in (f"src/shell/views/{name}", f"src/shell/dom/{name}.rs", f"src/shell/dom/{name}"):
        if os.path.exists(os.path.join(ROOT, taken)):
            # `dom/` holds renderers with no view of their own (`theme`, `util`, `components`, `mod`):
            # a name that matches one would replace it.
            print(f"new-window: {taken} exists — refusing to write over it; pick another NAME")
            return 1
    if '"' in title or "\\" in title:
        print("new-window: TITLE goes into Rust string literals; leave out quotes and backslashes")
        return 2
    bad = check_anchors()
    if bad:
        print("\n".join(bad))
        return 1
    v = dict(name=name, title=title, camel=camel(name))
    write(f"src/shell/views/{name}/mod.rs", MOD_RS.format(**v))
    write(f"src/shell/views/{name}/model.rs", MODEL_RS.format(**v))
    write(f"src/shell/dom/{name}.rs", DOM_RS.format(**v))
    insert_before(*ANCHORS["views_mod"], f"pub mod {name};\n")
    insert_before(*ANCHORS["dom_mod"], f"pub mod {name};\n")
    insert_before(*ANCHORS["registry_use"], f"    {name}::{camel(name)}Window,\n")
    insert_before(*ANCHORS["registry_list"], f"        {camel(name)}Window::window_type(),\n")
    insert_before(*ANCHORS["i18n"], f'    ("window.{name}", Message::Simple("{title}")),\n')
    insert_before(*ANCHORS["census"], f'    ("{name}", Care::ReReads("render_dom")),\n')
    insert_before(*ANCHORS["group"], f'                "{title}",\n')
    reg = read(ROSTER_FILE)
    m = ROSTER.search(reg)
    n = int(m.group(2)) + 1
    bumped = (f"{m.group(1)}// {n - 1} → {n}: {title} (`make new-window`).\n"
              f'{m.group(1)}assert_eq!(meta.len(), {n}, "the standard roster is {n} windows");\n')
    write(ROSTER_FILE, reg[: m.start()] + bumped + reg[m.end():])
    print(f"new-window: wrote src/shell/views/{name}/{{mod,model}}.rs and src/shell/dom/{name}.rs, and registered it.")
    print("  Next: `make test`, `make lint` (the i18n gates name the title's translations), `make wasm`,")
    print("  and close the window against S1–S8 (REFERENCE-UI-DESIGN.md §2) before calling it done.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
