//! Theme Editor window — look at every theme, and make your own: desktop themes (the app) and site themes (a
//! site's look). Three panes (12-19 (f)): **Gallery** (every theme as the app and as a site, `preview`),
//! **Desktop themes** (the app's tokens), **Site themes** (`shell::user_site_themes`).
//!
//! Architecture (settings-window pattern):
//! - The **model** (`model.rs`) is a thin typed accessor over the editor's
//!   per-window state entity; the themes themselves live in the runtime
//!   registry (`theme_tokens`) + the tree (`user_themes`).
//! - This **window** translates `Action`s into model calls.
//! - The **DOM renderer** (`crate::shell::dom::theme_editor`) consumes a pure
//!   [`ThemeEditorOutput`](model::ThemeEditorOutput); edit buffers live in
//!   DOM inputs, read back at preview/save time.

pub mod model;
pub mod preview;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use model::ThemeEditorModel;

use crate::adapters::entity::window_watch::WindowWatch;

pub struct ThemeEditorWindow {
    #[allow(dead_code)] // the window's identity, per the window-struct shape (`window_id` + `peer_id`); its model reads its own copy
    window_id: WindowId,
    peer_id: String,
    model: ThemeEditorModel,
    watch: WindowWatch,
}

impl ThemeEditorWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = ThemeEditorModel::new(window_id, peer_id.clone());
        let watch = WindowWatch::new();
        model.set_wake(watch.flag());
        Self { window_id, peer_id, model, watch }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "Theme Editor", // i18n-ignore — identity key; display via window.theme_editor
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, peer_id, pm| {
                let mut window = ThemeEditorWindow::new(id, peer_id.to_string());
                // Re-render on: our own state transitions (editing/status/
                // revision) …
                window.model.state().watch(pm, &mut window.watch);
                // … any theme change (another editor window, another tab,
                // the boot sync landing) — the dropdowns and rows read the
                // registry, which is synced from this prefix …
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::user_themes_prefix(crate::app_paths::APP_ID, &window.peer_id),
                );
                // … the person's site themes (the site pane lists and loads them, D27) …
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::user_site_themes_prefix(crate::app_paths::APP_ID, &window.peer_id),
                );
                // … and the settings entity (the in-use flag on Delete
                // follows the current chrome theme / site override).
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::settings_path(
                        crate::app_paths::APP_ID,
                        &window.peer_id,
                        crate::shell::views::settings::model::SETTINGS_PATH,
                    ),
                );
                Box::new(window)
            },
        }
    }
}

impl WindowView for ThemeEditorWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Theme Editor") // i18n-ignore — lookup key, resolves via catalog
    }

    fn type_name(&self) -> &'static str {
        "Theme Editor" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        if let Action::WindowEvent { event, value, .. } = action {
            match event.as_str() {
                "load_theme" => self.model.load_theme(value, peers),
                "create_theme" => self.model.create_theme(value, peers),
                "save_theme" => self.model.save_theme(value, peers),
                "revert_theme" => self.model.revert(peers),
                "delete_theme" => self.model.delete_theme(peers),
                "set_tab" => self.model.set_tab(value, peers),
                "look_at" => self.model.look_at(value, peers),
                "try_theme" => self.model.try_theme(value, peers),
                "use_theme" => self.model.use_theme(value, peers),
                "untry_theme" => self.model.untry(peers),
                "copy_as_desktop" => self.model.copy_as_desktop(value, peers),
                "copy_as_site" => self.model.copy_as_site(value, peers),
                "create_site" => self.model.create_site(value, peers),
                "load_site" => self.model.load_site(value, peers),
                "save_site" => self.model.save_site(value, peers),
                "save_site_text" => self.model.save_site_text(value, peers),
                "delete_site" => self.model.delete_site(peers),
                _ => {}
            }
        }
    }

    /// `B-270`: audited 12-05 (c) — no closure in its render reads or writes an
    /// element it captured (the chrome and the helpers it reaches included).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        let output = self.model.render_output(peers);
        crate::shell::dom::theme_editor::render(container, &output, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn flush() {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }

    #[tokio::test]
    async fn window_actions_drive_the_model() {
        let peers = Peers::new_direct();
        let wt = ThemeEditorWindow::window_type();
        assert_eq!(wt.name, "Theme Editor");
        let mut view = (wt.create)(1, peers.system_peer_id(), &peers);

        view.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: "create_theme".into(),
                value: "dark\x1fwindow-made".into(),
            },
            &peers,
        );
        flush().await;
        assert!(crate::base::theme_tokens::registered("window-made").is_some());

        view.handle_action(
            &Action::WindowEvent { window_id: 1, event: "delete_theme".into(), value: String::new() },
            &peers,
        );
        flush().await;
        assert!(crate::base::theme_tokens::registered("window-made").is_none());
    }
}
