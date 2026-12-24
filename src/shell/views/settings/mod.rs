//! Settings window — application configuration backed by entity state.
//!
//! Architecture:
//!
//! - The **model** (`model.rs`) is a thin typed accessor over the
//!   global settings entity (`app/entity-browser/settings/ui`). It
//!   holds **no in-memory state** because settings is shared across
//!   all Settings window instances — an in-memory mirror would go
//!   stale when another window writes the same path.
//! - This **window** is a thin controller that translates `Action`s
//!   into model method calls.
//! - The **DOM renderer** (`crate::shell::dom::settings`) consumes a pure
//!   [`SettingsOutput`](output::SettingsOutput) and never touches
//!   `Peers`.

pub mod model;
pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use model::{SettingsModel, SETTINGS_PATH};

use crate::adapters::entity::window_watch::WindowWatch;

pub struct SettingsWindow {
    #[allow(dead_code)] // the window's identity, per the window-struct shape (`window_id` + `peer_id`); its model reads its own copy
    window_id: WindowId,
    peer_id: String,
    model: SettingsModel,
    watch: WindowWatch,
}

impl SettingsWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = SettingsModel::new(window_id, peer_id.clone());
        Self {
            window_id,
            peer_id,
            model,
            watch: WindowWatch::new(),
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "Settings", // i18n-ignore — identity key; display via window.settings
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, peer_id, pm| {
                let mut window = SettingsWindow::new(id, peer_id.to_string());
                window.model.ensure_state(pm);
                // Subscribe to the global settings entity. Any settings
                // write — from this window, another instance, or any
                // other writer — flips the dirty flag. Routes to
                // ctx.store().subscribe in Direct mode and proxy.observe
                // in Worker mode via the Peers facade.
                let path = crate::app_paths::settings_path(crate::app_paths::APP_ID, &window.peer_id, SETTINGS_PATH);
                pm.watch_prefix(&mut window.watch, &window.peer_id, path);
                // The Theme + Site-appearance dropdowns render the theme
                // registry (built-ins + user themes), and user themes are a
                // projection of the themes prefix — watch it, or a theme
                // created/deleted in the Theme Editor (or another tab) leaves
                // these dropdowns stale (the rebuild-guard lesson: every
                // input to a render must be able to dirty it).
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::user_themes_prefix(crate::app_paths::APP_ID, &window.peer_id),
                );
                // Also watch the session config entity (Site & Surface
                // section) so a change here — or from boot / the status-bar
                // toggle — re-renders. On the Worker arm the cache mirror only
                // feeds subscribed prefixes, so this observe is what makes the
                // section reflect external writes.
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::shell::session_config::state_path(&window.peer_id),
                );
                // Site-target dropdown reads `{peer}/sites/` via L0
                // `.list`; on the Worker arm the cache mirror only feeds
                // *subscribed* prefixes, so watch the system peer's sites here
                // (the default target peer). Other peers' sites get watched
                // dynamically when the peer dropdown changes (`set_boot_peer`).
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::domain::content_site::paths::sites_prefix(&window.peer_id),
                );
                // Peer dropdown must REACT to the roster: a peer added/deleted
                // re-renders the control. The roster lives in the tree under the
                // peers-registry prefix (the single peer-membership reactivity
                // mechanism) — observe it. On delete the config self-heal also
                // writes the session config (subscribed above), so the selection
                // re-validates too.
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::peers_registry_prefix(
                        crate::app_paths::APP_ID,
                        &window.peer_id,
                    ),
                );
                // The Site boot-target picker lists every site in my store —
                // owned + cached foreign — via the derived site index
                // (`discovery::read_site_index`). Observe the index path so the
                // picker re-renders when an async refresh populates it, then
                // kick that refresh: "call it, let it populate, pick it up via
                // the subscription." The index is a materialized
                // `list_all_sites` type-query (the L1 query can't be awaited in
                // the sync render path).
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::site_index_path(crate::app_paths::APP_ID, &window.peer_id),
                );
                crate::domain::content_site::discovery::refresh_site_index(pm, &window.peer_id);
                // Notifications → *What notifies you*: each kind's choice lives with the notices (the SDK's `raise`
                // reads it there), so a change from here or another face re-renders.
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::base::notice_record::delivery_prefix(&window.peer_id),
                );
                Box::new(window)
            },
        }
    }
}

impl WindowView for SettingsWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Settings") // i18n-ignore — lookup key, resolves via catalog
    }

    fn type_name(&self) -> &'static str {
        "Settings" // i18n-ignore — stable type identifier, not UI text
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
                "set_theme" => self.model.set_theme(value, peers),
                "set_language" => self.model.set_language(value, peers),
                "set_site_appearance" => self.model.set_site_appearance(value, peers),
                "toggle_inspector" => self.model.toggle_inspector(peers),
                "toggle_autoconnect" => self.model.toggle_autoconnect(peers),
                "toggle_singleton_windows" => self.model.toggle_singleton_windows(peers),
                "toggle_top_banners" => self.model.toggle_top_banners(peers),
                "toggle_command_palette" => self.model.toggle_command_palette(peers),
                "set_notice_bell" => self.model.set_notice_bell(peers, value),
                "toggle_notice_popups" => self.model.toggle_notice_popups(peers),
                "set_notice_delivery" => {
                    // `{kind}:{choice}` (the renderer's radio value). A choice this build does not know is refused.
                    let parsed = value.split_once(':').and_then(|(kind, choice)| {
                        Some((kind, crate::base::notice_record::Delivery::from_key(choice)?))
                    });
                    match parsed {
                        Some((kind, choice)) => crate::shell::app::notices::set_delivery(peers, &self.peer_id, kind, choice),
                        None => tracing::warn!(value = %value, "settings: not a notice delivery choice"),
                    }
                }
                "toggle_restore_windows" => self.model.toggle_restore_windows(peers),
                "set_windowing_mode" => self.model.set_windowing_mode(peers, value),
                "set_tile_preset" => self.model.set_tile_preset(peers, value),
                "set_new_window_at" => self.model.set_new_window_at(peers, value),
                "toggle_status_gauges" => self.model.toggle_status_gauges(peers),
                // Site & Surface — the startup-surface (peer, kind, target).
                "set_boot_kind" => self.model.set_boot_kind(value, peers),
                "set_boot_peer" => {
                    self.model.set_boot_peer(value, peers);
                    // The newly-selected peer's site list reads through the
                    // cache mirror on the Worker arm — observe its sites prefix
                    // so the Site target dropdown populates (the cross-peer half
                    // of the Worker-cache gotcha). `&mut self` here gives us the
                    // watch; idempotent re-subscribes are bounded by peer count.
                    if !value.is_empty() {
                        peers.watch_prefix(
                            &mut self.watch,
                            value,
                            crate::domain::content_site::paths::sites_prefix(value),
                        );
                    }
                }
                "set_boot_target" => self.model.set_boot_target(value, peers),
                "toggle_show_toggle" => self.model.toggle_show_toggle(peers),
                "toggle_fast_paint" => self.model.toggle_fast_paint(peers),
                "set_unsaved_limit" => self.model.set_unsaved_limit(value),
                _ => {}
            }
        }
    }

    /// `B-270`'s first window: built only from the component atoms, none of
    /// which captures its element.
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        let output = self.model.render_output(peers);
        crate::shell::dom::settings::render(container, &output, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{SettingsState, SETTINGS_PATH};

    fn make_peers() -> Peers {
        Peers::new_direct()
    }

    fn settings_path(peers: &Peers) -> String {
        let pid = peers.primary_peer_id();
        crate::app_paths::settings_path(crate::app_paths::APP_ID, pid, SETTINGS_PATH)
    }

    async fn flush_writes() {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    #[tokio::test]
    async fn factory_creates_with_initial_state() {
        let peers = make_peers();
        let wt = SettingsWindow::window_type();
        let _view = (wt.create)(1, peers.primary_peer_id(), &peers);
        // factory's ensure_state path is now dispatch_write (async).
        // Wait for the put to propagate.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let path = settings_path(&peers);
        let entity = peers.get_entity(peers.primary_peer_id(), &path);
        assert!(entity.is_some(), "initial state should be written to tree");
        assert_eq!(entity.unwrap().entity_type, "app/state/setting");
    }

    #[tokio::test]
    async fn handle_action_writes_to_global_path() {
        let peers = make_peers();
        let wt = SettingsWindow::window_type();
        let mut view = (wt.create)(1, peers.primary_peer_id(), &peers);

        view.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: "set_theme".into(),
                value: "light".into(),
            },
            &peers,
        );
        flush_writes().await;

        let entity = peers.get_entity(peers.primary_peer_id(), &settings_path(&peers)).unwrap();
        assert_eq!(SettingsState::from_entity(&entity).theme, "light");
    }

    /// The unsaved-bytes bound is the DEVICE's, off by default, and not a tree
    /// write: choosing one shows as chosen, and nothing under the settings path
    /// changes (`persistence::unsaved_limit`).
    #[tokio::test]
    async fn the_unsaved_limit_is_off_by_default_and_chosen_outside_the_tree() {
        let peers = make_peers();
        let wt = SettingsWindow::window_type();
        let mut view = (wt.create)(1, peers.primary_peer_id(), &peers);
        let model = model::SettingsModel::new(1, peers.primary_peer_id().to_string());
        let selected = |m: &model::SettingsModel| {
            m.render_output(&peers)
                .unsaved_limit
                .into_iter()
                .find(|o| o.selected)
                .map(|o| o.value)
        };
        assert_eq!(selected(&model).as_deref(), Some("0"), "off by default");
        flush_writes().await; // the window seeds its defaults as it opens
        let before = peers.get_entity(peers.primary_peer_id(), &settings_path(&peers));

        view.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: "set_unsaved_limit".into(),
                value: "256".into(),
            },
            &peers,
        );
        flush_writes().await;
        assert_eq!(selected(&model).as_deref(), Some("256"));
        assert_eq!(
            peers.get_entity(peers.primary_peer_id(), &settings_path(&peers)),
            before,
            "a device setting: the tree is unchanged"
        );
        // An earlier build offered 64 MiB: still in force, so still shown.
        crate::adapters::storage::persistence::unsaved_limit::choose_mib(64);
        assert_eq!(selected(&model).as_deref(), Some("64"), "not shown as off");
        crate::adapters::storage::persistence::unsaved_limit::choose_mib(0);
    }

    #[tokio::test]
    async fn multiple_windows_share_state() {
        let peers = make_peers();
        let wt = SettingsWindow::window_type();
        let mut v1 = (wt.create)(1, peers.primary_peer_id(), &peers);
        let mut v2 = (wt.create)(2, peers.primary_peer_id(), &peers);

        v1.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: "set_theme".into(),
                value: "light".into(),
            },
            &peers,
        );
        flush_writes().await;

        let entity = peers.get_entity(peers.primary_peer_id(), &settings_path(&peers)).unwrap();
        assert_eq!(SettingsState::from_entity(&entity).theme, "light");

        v2.handle_action(
            &Action::WindowEvent {
                window_id: 2,
                event: "toggle_autoconnect".into(),
                value: String::new(),
            },
            &peers,
        );
        flush_writes().await;

        let entity = peers.get_entity(peers.primary_peer_id(), &settings_path(&peers)).unwrap();
        let state = SettingsState::from_entity(&entity);
        assert_eq!(state.theme, "light");
        assert!(state.auto_connect);
    }

    #[tokio::test]
    async fn second_window_does_not_overwrite_state() {
        let peers = make_peers();
        let wt = SettingsWindow::window_type();
        let mut v1 = (wt.create)(1, peers.primary_peer_id(), &peers);
        v1.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: "set_theme".into(),
                value: "light".into(),
            },
            &peers,
        );
        flush_writes().await;

        let _v2 = (wt.create)(2, peers.primary_peer_id(), &peers);

        let entity = peers.get_entity(peers.primary_peer_id(), &settings_path(&peers)).unwrap();
        assert_eq!(SettingsState::from_entity(&entity).theme, "light");
    }
}
