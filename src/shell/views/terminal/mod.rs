//! **Terminal** — a shell on a native peer (`B-375`). One question: *give me a shell on that
//! computer.* The work is `crate::domain::terminal` (the verbs and the session); this window picks
//! the native peer that offers one, opens it, and draws its screen.
//!
//! **Which native peer, and which program, is the peer's to say**: its settings record
//! (`entity_browser_host_settings`, mirrored per managed peer) names the program its grant to this
//! window admits, only while it serves `host/process`. No record says so ⇒ the window says where
//! to turn it on, and offers nothing.

pub mod echo;
pub mod predict;

use std::cell::RefCell;
use std::rc::Rc;

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::domain::terminal::{Change, Session};
use crate::shell::action::Action;
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

/// The durable spawn/lookup key.
pub const TYPE_NAME: &str = "Terminal"; // i18n-ignore — identity key; display via window.terminal

/// Open a shell. `value`: `{host}\x1f{program}`.
pub const OPEN_EVENT: &str = "term_open";
/// Hang the open shell up.
pub const HANG_UP_EVENT: &str = "term_hang_up";

/// A native peer that offers this window a shell, and the program its grant names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub host: String,
    pub program: String,
}

/// ⭐ **Who offers a shell**: every managed native peer whose own record says it serves a terminal
/// and names the program, read from this peer's mirror of those records. Derived, never kept.
pub fn offers(peers: &Peers, system_pid: &str) -> Vec<Offer> {
    crate::adapters::desktop::device_authorizations::managed_peers(peers, system_pid)
        .into_iter()
        .filter_map(|host| {
            let path = crate::app_paths::backend_settings_entry_path(crate::app_paths::APP_ID, system_pid, &host);
            let record = peers
                .get_entity(system_pid, &path)
                .and_then(|e| entity_browser_host_settings::HostSettingsRecord::from_entity(&e).ok())?;
            let program = record.terminal_program.filter(|_| record.terminal_serving)?;
            Some(Offer { host, program })
        })
        .collect()
}

pub struct TerminalWindow {
    window_id: WindowId,
    /// The system peer: the caller the native peer's grant names.
    peer_id: String,
    watch: WindowWatch,
    session: Option<Rc<Session>>,
    /// The screen on the page, once drawn. Held here so a redraw keeps it and the session's output
    /// is written to it directly (`crate::shell::dom::terminal`).
    #[cfg(target_arch = "wasm32")]
    pane: Rc<RefCell<Option<Rc<crate::shell::dom::terminal::Pane>>>>,
    #[cfg(not(target_arch = "wasm32"))]
    pane: Rc<RefCell<Option<()>>>,
}

impl TerminalWindow {
    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, _peer_id, pm| {
                let sys = pm.system_peer_id().to_string();
                let mut window = TerminalWindow {
                    window_id: id,
                    peer_id: sys.clone(),
                    watch: WindowWatch::new(),
                    session: None,
                    pane: Rc::new(RefCell::new(None)),
                };
                // Which native peers we manage, and what each one's record says it offers: the
                // window redraws when a peer turns its terminal on or off.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys,
                    crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys),
                );
                pm.watch_prefix(
                    &mut window.watch,
                    &sys,
                    crate::app_paths::backend_settings_prefix(crate::app_paths::APP_ID, &sys),
                );
                Box::new(window)
            },
        }
    }

    fn open(&mut self, peers: &Peers, host: &str, program: &str) {
        let dirty = self.watch.flag();
        let pane = Rc::downgrade(&self.pane);
        let on_change = move |change: Change| match change {
            Change::State => dirty.mark(),
            Change::Output(bytes, pushed) => {
                #[cfg(target_arch = "wasm32")]
                if let Some(pane) = pane.upgrade() {
                    if let Ok(p) = pane.try_borrow() {
                        // The echo's figure moved: the status line says it.
                        if p.as_ref().is_some_and(|p| p.write(&bytes, pushed)) {
                            dirty.mark();
                        }
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = (&pane, bytes, pushed);
            }
        };
        // Opened at a nominal size; the pane measures itself and resizes as soon as it is drawn.
        self.session = Session::open(&peers.folder_peer(&self.peer_id), host, program, 80, 24, on_change);
        self.watch.mark_dirty();
    }
}

impl WindowView for TerminalWindow {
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

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { window_id, event, value } = action else {
            return;
        };
        if *window_id != self.window_id {
            return;
        }
        match event.as_str() {
            OPEN_EVENT => {
                if let Some((host, program)) = value.split_once('\u{1f}') {
                    self.open(peers, host, program);
                }
            }
            HANG_UP_EVENT => {
                if let Some(s) = &self.session {
                    s.hang_up();
                }
            }
            _ => {}
        }
    }

    /// The doorbell on the native peer can be opened only once the shell exists; this is the hook
    /// that has `Peers` every frame, and it does something once.
    fn tick(&mut self, peers: &Peers) {
        if let Some(s) = &self.session {
            s.attach_doorbell(&peers.folder_peer(&self.peer_id));
        }
    }

    /// The screen is a kept element the session repaints itself; every other element is drawn from
    /// the session's state, and no closure captures an element (the pane owns its own listeners).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        let offers = offers(peers, &self.peer_id);
        let name = |pid: &str| crate::shell::views::display_name(peers, pid);
        crate::shell::dom::terminal::render(container, ctx, self.session.as_ref(), &self.pane, &offers, &name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window offers a shell only where the native peer's own record says it serves one and
    /// names the program; a record that is off, or a peer we do not manage, offers nothing.
    /// Mark `host` managed (its ledger was read) and mirror `rec` as its settings.
    fn mirror(peers: &Peers, host: &str, rec: &entity_browser_host_settings::HostSettingsRecord) {
        let sys = peers.system_peer_id().to_string();
        peers.seed_write(
            &sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, host),
            crate::adapters::desktop::backend_auth::BackendAuthObservation::ok(host, vec![]).to_entity(),
        );
        peers.seed_write(
            &sys,
            crate::app_paths::backend_settings_entry_path(crate::app_paths::APP_ID, &sys, host),
            rec.to_entity().unwrap(),
        );
    }

    /// The window offers a shell only where the native peer's own record says it serves one and
    /// names the program; a record that is asked-for and not served offers nothing.
    #[test]
    fn a_shell_is_offered_only_by_a_managed_peer_whose_record_serves_one() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        assert!(offers(&peers, &sys).is_empty(), "nothing managed, nothing offered");
        let asked = entity_browser_host_settings::HostSettingsRecord { terminal: true, ..Default::default() };
        mirror(&peers, "HostAsked", &asked);
        let serving = entity_browser_host_settings::HostSettingsRecord {
            terminal: true,
            terminal_serving: true,
            terminal_program: Some("/bin/zsh".into()),
            ..Default::default()
        };
        mirror(&peers, "HostOn", &serving);
        assert_eq!(offers(&peers, &sys), vec![Offer { host: "HostOn".into(), program: "/bin/zsh".into() }]);
    }
}
