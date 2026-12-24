//! ⭐ **The Notifications window — the history** (toolset model §6b item 3; operator 12-18 (d): *"click to open the
//! notification center window, which gives you … a history view … see them, dismiss them, delete them"*).
//!
//! Every record (`base::notice_record`), newest first, each with *Open*, *Dismiss* and *Delete*; *Mark all as read*
//! and *Delete dismissed* for the list. The window keeps nothing of its own: the records are the system peer's, read
//! every render under this window's own subscription (D27). **It writes nothing either**: every button is an
//! app-level [`Action`](crate::shell::action::Action) the app carries out through `shell::app::notices`, the same
//! road the drop-down's buttons take — so the two faces cannot disagree about what *dismiss* means.
//!
//! System-scoped: the person's notifications are the system peer's, whichever peer a desk is looking at.

pub mod model;

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::windowing::window::{WindowType, WindowView};

/// The window type's identity key — what the drop-down's *All notifications* opens.
pub const TYPE_NAME: &str = "Notifications"; // i18n-ignore — identity key; display via window.notifications

pub struct NotificationsWindow {
    peer_id: String,
    watch: WindowWatch,
}

impl NotificationsWindow {
    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |_id, peer_id, pm| {
                let mut window = NotificationsWindow { peer_id: peer_id.to_string(), watch: WindowWatch::new() };
                pm.watch_prefix(&mut window.watch, peer_id, crate::base::notice_record::notices_prefix(peer_id));
                Box::new(window)
            },
        }
    }
}

impl WindowView for NotificationsWindow {
    fn title(&self) -> String {
        crate::i18n::window_title(TYPE_NAME)
    }

    fn type_name(&self) -> &'static str {
        TYPE_NAME
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// Built only from component atoms and plain elements, none of which captures its element (as Settings).
    fn redraws_in_place(&self) -> bool {
        true
    }

    /// Nothing is aimed at this window: its buttons are app-level actions (`shell::app::notices`).
    fn handle_action(&mut self, _action: &crate::shell::action::Action, _peers: &Peers) {}

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::util::DomCtx) {
        let records = crate::shell::app::notices::read_all(peers, &self.peer_id);
        crate::shell::dom::notifications::render(container, &model::view(&records), ctx);
    }
}
