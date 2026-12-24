//! **Keybinds** — every key the app binds, in a window of its own (moved out of
//! Settings 12-03 (f), the operator: *"just add a keybinds window"*).
//!
//! Read-only: the rows come from `crate::shell::keyboard`'s tables — the one
//! the document listener matches against, so the window cannot list a key that
//! does something else. Nothing here is chosen, so nothing is stored and the
//! window watches nothing.

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::action::Action;
use crate::shell::windowing::window::{WindowType, WindowView};

pub struct KeybindsWindow {
    peer_id: String,
    watch: WindowWatch,
}

impl KeybindsWindow {
    pub fn window_type() -> WindowType {
        WindowType {
            name: "Keybinds", // i18n-ignore — identity key; display via window.keybinds
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |_id, peer_id, _pm| {
                Box::new(KeybindsWindow { peer_id: peer_id.to_string(), watch: WindowWatch::new() })
            },
        }
    }
}

impl WindowView for KeybindsWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Keybinds") // i18n-ignore — lookup key, resolves via catalog
    }

    fn type_name(&self) -> &'static str {
        "Keybinds" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    fn handle_action(&mut self, _action: &Action, _peers: &Peers) {}

    /// `B-270`: audited 12-05 (c) — no closure in its render reads or writes an
    /// element it captured (the chrome and the helpers it reaches included).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, _peers: &Peers, _ctx: &crate::shell::dom::DomCtx) {
        crate::shell::dom::keybinds::render(container);
    }
}
