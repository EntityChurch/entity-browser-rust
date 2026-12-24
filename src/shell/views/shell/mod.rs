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

/// The Shell window's identity key.
pub const TYPE_NAME: &str = "Shell"; // i18n-ignore — identity key; display via window.shell

pub struct ShellWindow {
    window_id: WindowId,
    peer_id: String,
    model: ShellModel,
    watch: WindowWatch,
    /// ⭐ This window shows **the default session** ([`ShellModel::zero`]) — the one the command palette runs in
    /// (operator 12-21: *"if a shell doesn't exist, you make a shell"*). The first Shell opened on the primary
    /// peer while no other shows it takes it; every Shell after that is a session of its own.
    attached: bool,
    /// The default session's [`ShellModel::revision`] as last drawn: the palette prints into the same session, and
    /// nothing else tells this window it did. Unused by a Shell of its own.
    seen_rev: u64,
}

impl ShellWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = ShellModel::new(window_id, peer_id.clone());
        Self { window_id, peer_id, model, watch: WindowWatch::new(), attached: false, seen_rev: 0 }
    }

    /// A Shell on the default session, held by this window until it closes. `None` when another window holds it.
    fn attached(window_id: WindowId, peers: &Peers) -> Option<Self> {
        let model = ShellModel::claim_zero(peers, window_id)?;
        let seen_rev = model.revision();
        Some(Self {
            window_id,
            peer_id: model.peer_id().to_string(),
            model,
            watch: WindowWatch::new(),
            attached: true,
            seen_rev,
        })
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::Peer,
            create: |id, peer_id, pm| {
                // The default session when it is this peer's and no Shell shows it; else a session of its own.
                let attached = (peer_id == pm.primary_peer_id()).then(|| ShellWindow::attached(id, pm)).flatten();
                if let Some(window) = attached {
                    let state = crate::app_paths::shell_zero_state_path(crate::app_paths::APP_ID, &window.peer_id);
                    return Box::new(window.watching(state, pm));
                }
                let mut window = ShellWindow::new(id, peer_id.to_string());
                window.model.initialize(pm);
                // Subscribe to the window's own state path so external
                // writes (e.g. async `exec` completing) re-render.
                let state = crate::app_paths::window_state_path(
                    crate::app_paths::APP_ID,
                    &window.peer_id,
                    window.window_id,
                );
                Box::new(window.watching(state, pm))
            },
        }
    }

    /// The subscriptions every Shell holds: its kept state, liveness, and the connections registry.
    fn watching(mut self, state: String, pm: &Peers) -> Self {
        pm.watch_prefix(&mut self.watch, &self.peer_id, state);
        // The kernel liveness surface, because `net` reports whether
        // the signaling node is answering. On the Worker arm an
        // unsubscribed read hits an unseeded cache mirror and returns
        // `Unknown` forever — a preflight that always says "nothing has
        // dialled it" would be worse than no row at all. Every vantage,
        // never a subset (see the helper).
        crate::adapters::connectivity::peer_liveness::watch_all_vantages(pm, &mut self.watch);
        // ⭐ The CONNECTIONS registry, on the **system** peer — where
        // `connections::read_connected` resolves it, whichever peer
        // this shell is bound to. **Read here and subscribed by
        // nothing until 2026-10-29**, in two places:
        // `PeersSession::connected_peers` (what the `peers` verb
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
            &mut self.watch,
            &sys_pid,
            crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
        );
        self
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

impl Drop for ShellWindow {
    /// A closed window lets the default session go: the next Shell opened takes it.
    fn drop(&mut self) {
        if self.attached {
            model::release_zero(self.window_id);
        }
    }
}

/// The open window showing the default session, if any — what *Open in Shell* shows.
pub fn default_session_window() -> Option<WindowId> {
    model::zero_holder()
}

impl WindowView for ShellWindow {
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
        // The default session: a line the palette ran is in it too — and an identical history entry changes no
        // stored byte, so no subscription would say so.
        if self.attached {
            let rev = self.model.revision();
            if rev != self.seen_rev {
                self.seen_rev = rev;
                self.watch.mark_dirty();
            }
        }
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
        model::hold_default_session(&peers); // a Shell of its own: its state is at its window's id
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
        model::hold_default_session(&peers); // a Shell of its own: its state is at its window's id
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

    /// ⭐ **The default session** (operator 12-21: *"if a shell doesn't exist, you make a shell"*): the first Shell
    /// opened shows the session the palette runs in — its echo, its output and its history — and learns of the
    /// palette's lines from the session, since no stored byte need change. A line offered from the palette waits at
    /// its prompt. A second Shell is a session of its own; closing the first lets the next one take it.
    #[tokio::test]
    async fn the_first_shell_shows_the_palettes_session_and_the_next_is_its_own() {
        use crate::shell::windowing::window::WindowView;
        let peers = make_peers();
        let pid = peers.primary_peer_id().to_string();
        let palette = model::ShellModel::zero(&peers);
        palette.handle_submit("pwd", &peers, model::SHELL_ZERO_ID, WindowWatch::new().flag());
        palette.save_state(&peers);
        flush_writes().await;

        assert_eq!(default_session_window(), None, "no Shell open yet");
        let mut window = ShellWindow::attached(21, &peers).expect("the first Shell takes the default session");
        assert_eq!(window.type_name(), TYPE_NAME, "an ordinary Shell window");
        assert_eq!(default_session_window(), Some(21));
        let shown = window.model.render_output();
        assert!(
            shown.scrollback.iter().any(|e| matches!(e.as_ref(), output::ScrollbackEntry::PromptEcho { line, .. } if line == "pwd")),
            "the palette's line is in the first Shell"
        );
        assert_eq!(window.model.state_snapshot().history, vec!["pwd"]);

        // Kept beside the windows' states, not at the window's id.
        let kept = peers
            .get_entity(&pid, &crate::app_paths::shell_zero_state_path(crate::app_paths::APP_ID, &pid))
            .expect("the default session's history is kept in the tree");
        assert_eq!(model::ShellState::from_entity(&kept).history, vec!["pwd"]);

        // The palette prints again: the open window is told by the session.
        window.watch.take_dirty();
        palette.handle_submit("pwd", &peers, model::SHELL_ZERO_ID, WindowWatch::new().flag());
        window.tick(&peers);
        assert!(window.watch.take_dirty(), "a line run in the palette redraws the Shell showing it");

        palette.offer_line("tail /x");
        window.tick(&peers);
        assert!(window.watch.take_dirty());
        assert_eq!(window.model.render_output().draft, "tail /x", "an offered line waits at the prompt");

        // A second Shell, through the window type, is its own session.
        let second = (ShellWindow::window_type().create)(22, &pid, &peers);
        assert_eq!(default_session_window(), Some(21), "the first keeps it");
        drop(second);
        let plain = ShellWindow::new(23, pid.clone());
        assert_eq!(plain.model.state_snapshot().history, Vec::<String>::new(), "a Shell of its own starts empty");

        // Closed, the first lets it go; the next Shell opened takes it.
        drop(window);
        assert_eq!(default_session_window(), None);
        let _next = (ShellWindow::window_type().create)(24, &pid, &peers);
        assert_eq!(default_session_window(), Some(24));
    }

    #[tokio::test]
    async fn shell_clear_wipes_persisted_scrollback() {
        let peers = make_peers();
        model::hold_default_session(&peers); // a Shell of its own: its state is at its window's id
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
