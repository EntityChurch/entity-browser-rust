//! Entity shell window — 10th window, leading-edge feature surface.

pub mod binding;
pub mod model;
pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use model::ShellModel;

use crate::adapters::entity::window_watch::WindowWatch;

pub struct ShellWindow {
    window_id: WindowId,
    peer_id: String,
    model: ShellModel,
    watch: WindowWatch,
}

impl ShellWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = ShellModel::new(window_id, peer_id.clone());
        Self {
            window_id,
            peer_id,
            model,
            watch: WindowWatch::new(),
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "Shell", // i18n-ignore — identity key; display via window.shell
            scope: crate::shell::windowing::window::WindowScope::Peer,
            create: |id, peer_id, pm| {
                let mut window = ShellWindow::new(id, peer_id.to_string());
                window.model.initialize(pm);
                // Subscribe to the window's own state path so external
                // writes (e.g. async `exec` completing) re-render.
                let state = crate::app_paths::window_state_path(
                    crate::app_paths::APP_ID,
                    &window.peer_id,
                    window.window_id,
                );
                pm.watch_prefix(&mut window.watch, &window.peer_id, state);
                // The kernel liveness surface, because `net` reports whether
                // the signaling node is answering. On the Worker arm an
                // unsubscribed read hits an unseeded cache mirror and returns
                // `Unknown` forever — a preflight that always says "nothing has
                // dialled it" would be worse than no row at all. Every vantage,
                // never a subset (see the helper).
                crate::adapters::connectivity::peer_liveness::watch_all_vantages(pm, &mut window.watch);
                // ⭐ The CONNECTIONS registry, on the **system** peer — where
                // `connections::read_connected` resolves it, whichever peer
                // this shell is bound to. **Read here and subscribed by
                // nothing until 2026-10-29**, in two places:
                // `PeersBinding::connected_peers` (what the `peers` verb
                // reports, and the enumeration the binding's own doc calls
                // *"the source of truth for currently connected remotes"*) and
                // `complete_alias` (tab-completing a connected peer's label).
                // On the Worker arm a sync `tree_listing` answers from the
                // per-prefix cache mirror, so both read an empty registry and
                // the shell reported no connected remotes to someone who had
                // them.
                //
                // Six other windows already watched this prefix, which is what
                // made it look covered: whether the shell's `peers` verb was
                // right depended on which other window happened to be open.
                let sys_pid = pm.system_peer_id().to_string();
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                Box::new(window)
            },
        }
    }
}

impl ShellWindow {
    /// Install a `tail <prefix>` subscription on this window's
    /// `WindowWatch`. The subscription's lifetime is tied to the
    /// watch — closing the window drops it. Each `ChangeOp` event
    /// appends a Listing (Put) or Error (Remove) row to the model's
    /// scrollback and marks the watch dirty so the next render
    /// rebuilds.
    fn install_tail(&mut self, prefix: &str, peers: &Peers) {
        // Tail subscribes against the **bound peer**'s tree — the
        // prefix's first segment is part of the address, not a peer
        // selector. (To tail another peer's tree, open a shell on
        // that peer.)
        let pid = self.peer_id.clone();

        // Soft-cancellation: register an active flag and capture a
        // clone into the callback. `untail` flips the flag → callback
        // no-ops on subsequent events. The underlying subscription
        // handle stays parked on the watch until the window closes —
        // wasted SDK-side dispatch but no plumbing through Peers to
        // get the handle back.
        let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        self.model.tails.lock().unwrap().push(
            crate::shell::views::shell::model::TailEntry {
                prefix: prefix.to_string(),
                active: active.clone(),
            },
        );

        let scrollback = self.model.inner.clone();
        peers.observe_with_events(
            &mut self.watch,
            &pid,
            prefix.to_string(),
            move |op| {
                if !active.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                use crate::shell::views::shell::output::ScrollbackEntry;
                let entry = match op {
                    crate::adapters::entity::peers::ChangeOp::Put { path } => {
                        ScrollbackEntry::Listing(format!("+ {}", path))
                    }
                    crate::adapters::entity::peers::ChangeOp::Remove { path } => {
                        ScrollbackEntry::ErrorText(format!("- {}", path))
                    }
                    crate::adapters::entity::peers::ChangeOp::Resync => {
                        ScrollbackEntry::Info("(tail resync — events dropped)".into()) // i18n-ignore — shell console output (§6)
                    }
                };
                scrollback.lock().unwrap().push(entry);
            },
        );
    }
}

impl WindowView for ShellWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Shell") // i18n-ignore — lookup key
    }

    fn type_name(&self) -> &'static str {
        "Shell" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// AP41 on the Shell — and this is the instance of the class that was
    /// **destructive** rather than merely lossy, so read
    /// [`ShellModel::initialize`] before treating this as the whole fix: the
    /// clobbering seed is repaired there, and this only restores the read.
    ///
    /// The adopt merges field-by-field because `scrollback` is session-only;
    /// assigning a decoded state over the live one would wipe what is on
    /// screen. See [`ShellModel::hydrate_durable`].
    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        self.model.spawn_hydrate_durable(_peers);
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let dirty = match action {
            Action::ShellSubmit { window_id, line } if *window_id == self.window_id => {
                self.model
                    .handle_submit(line, peers, self.window_id, self.watch.flag());
                true
            }
            Action::ShellHistoryPrev { window_id, current } if *window_id == self.window_id => {
                self.model.history_prev(current)
            }
            Action::ShellHistoryNext { window_id, current } if *window_id == self.window_id => {
                self.model.history_next(current)
            }
            Action::ShellClear(id) if *id == self.window_id => {
                self.model.clear();
                true
            }
            Action::ShellTabComplete { window_id, partial } if *window_id == self.window_id => {
                self.model.complete(partial, peers)
            }
            Action::ShellTail { window_id, prefix } if *window_id == self.window_id => {
                self.install_tail(prefix, peers);
                // Subscription handle parked on the watch; no model
                // state changed yet (events arrive async). The seed
                // emits initial entries which DO flip the dirty flag
                // via the callback, so the rebuild lands naturally.
                false
            }
            Action::WindowEvent { window_id, event, value } if *window_id == self.window_id => {
                match event.as_str() {
                    // Per-keystroke draft tracking so the model has
                    // the user's in-progress text on hand when an
                    // unrelated rebuild fires (exec completion,
                    // scrollback append, etc.). Intentionally returns
                    // `false` so each character doesn't write the
                    // shell state entity — that would thrash the tree
                    // and re-dirty the watch on every keystroke,
                    // causing a rebuild storm. Refresh loses the
                    // typed-but-unsubmitted text; the shell convention.
                    "set_draft" => {
                        self.model.set_draft(value);
                        false
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if dirty {
            // **Mark dirty here, not via the state-path subscription.** The
            // scrollback is *session* state — `to_entity` deliberately does not
            // persist it — so a submission can change what the user sees while
            // changing nothing we store: `record_submit` skips a consecutive
            // duplicate, and the put that follows is then byte-identical.
            // Content-addressed, identical bytes are not a change, no event
            // fires, and the section never rebuilds, so everything the shell
            // printed stays in the model and off the screen.
            //
            // The subscription stays — it is what re-renders on writes we did
            // not make here (an async `exec` completing). It just cannot be the
            // trigger for our own output.
            self.watch.mark_dirty();
            self.model.save_state(peers);
        }
    }

    /// Drive a running `meet` (`crate::adapters::connectivity::rendezvous`). This is where the round
    /// trips a meet needs get their `&Peers`; nothing else in the shell runs per
    /// frame. Free when no meet is running — one lock and a `None`.
    fn tick(&mut self, peers: &Peers) {
        self.model.pump_meet(peers, &self.watch.flag());
    }

    /// `B-270`: audited 12-05 (c) — no closure in its render reads or writes an
    /// element it captured (the chrome and the helpers it reaches included).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        _peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        // Forward any follow-up actions a verb produced
        // (`peer create`, `peer delete`, …) into the renderer's
        // shared queue. Two-frame propagation; cheap.
        let pending = self.model.drain_pending_actions();
        if !pending.is_empty() {
            ctx.actions.extend(pending);
        }
        let output = self.model.render_output();
        crate::shell::dom::shell::render(container, &output, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_peers() -> Peers {
        Peers::new_direct()
    }

    async fn flush_writes() {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    #[tokio::test]
    async fn factory_writes_initial_state() {
        let peers = make_peers();
        let wt = ShellWindow::window_type();
        let _view = (wt.create)(3, peers.primary_peer_id(), &peers);
        flush_writes().await;

        let path = crate::app_paths::window_state_path(
            crate::app_paths::APP_ID,
            peers.primary_peer_id(),
            3,
        );
        let entity = peers
            .get_entity(peers.primary_peer_id(), &path)
            .expect("initial shell state should land in the tree");
        assert_eq!(entity.entity_type, "app/state/shell");
    }

    #[tokio::test]
    async fn shell_submit_records_history_and_persists() {
        let peers = make_peers();
        let pid = peers.primary_peer_id().to_string();
        let wt = ShellWindow::window_type();
        let mut view = (wt.create)(5, &pid, &peers);
        flush_writes().await;

        view.handle_action(
            &Action::ShellSubmit {
                window_id: 5,
                line: "pwd".into(),
            },
            &peers,
        );
        flush_writes().await;

        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 5);
        let entity = peers.get_entity(&pid, &path).unwrap();
        let state = model::ShellState::from_entity(&entity);
        assert_eq!(state.history, vec!["pwd"]);
    }

    #[tokio::test]
    async fn shell_clear_wipes_persisted_scrollback() {
        let peers = make_peers();
        let pid = peers.primary_peer_id().to_string();
        let wt = ShellWindow::window_type();
        let mut view = (wt.create)(9, &pid, &peers);
        flush_writes().await;

        view.handle_action(
            &Action::ShellSubmit {
                window_id: 9,
                line: "foo".into(),
            },
            &peers,
        );
        flush_writes().await;
        view.handle_action(&Action::ShellClear(9), &peers);
        flush_writes().await;

        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 9);
        let entity = peers.get_entity(&pid, &path).unwrap();
        let state = model::ShellState::from_entity(&entity);
        assert!(state.scrollback.is_empty());
    }
}
