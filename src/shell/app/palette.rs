//! **The command palette's runner** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §4b). A line the person chose
//! in the palette runs here, in **the default session** ([`ShellModel::zero`]) — `handle_submit`, the same registry and
//! dispatcher as a Shell window — so the palette is a face over the verbs and never a second vocabulary (§2a §3.6).
//! Every line it runs is in that session's history and scrollback, which *Open in Shell* shows in a Shell window.
//! The DOM half (`crate::shell::dom::command_palette`) owns what is shown and asks consent; this owns running.
#![cfg(target_arch = "wasm32")]

use std::sync::Arc;

use super::*;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::windowing::act::act;
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use crate::shell::views::shell::model::{ShellModel, SHELL_ZERO_ID};
use crate::shell::views::shell::output::ScrollbackEntry;

pub(super) struct PaletteRunner {
    model: ShellModel,
    /// Marked by an async verb when its result lands (`query`, `exec`, `cat` reading a body).
    watch: WindowWatch,
}

/// The rows the last line produced: from its prompt echo on.
fn last_run(scrollback: &[Arc<ScrollbackEntry>]) -> Vec<Arc<ScrollbackEntry>> {
    let start = scrollback
        .iter()
        .rposition(|e| matches!(e.as_ref(), ScrollbackEntry::PromptEcho { .. }))
        .unwrap_or(0);
    scrollback[start..].to_vec()
}

/// A palette `open` goes to the open window (`crate::shell::command_palette::as_navigation`).
fn navigations(follow: Vec<Action>, primary: &str) -> Vec<Action> {
    follow.into_iter().map(|a| crate::shell::command_palette::as_navigation(a, primary)).collect()
}

fn failed(rows: &[Arc<ScrollbackEntry>]) -> bool {
    rows.iter().any(|e| matches!(e.as_ref(), ScrollbackEntry::Error(_) | ScrollbackEntry::ErrorText(_)))
}

impl EntityApp {
    /// Run one palette line. Its follow-ups (an opened window, a created peer) go to the frame's queue exactly as
    /// a Shell window's do; a run that queued one and raised no error closes the palette, anything else shows its
    /// output under the input.
    pub(super) fn palette_run(&mut self, line: &str) {
        let peers = &self.peer_manager;
        // The default session is the primary peer's: a primary that changed since the last line gets its own.
        if self.palette.as_ref().is_some_and(|r| r.model.peer_id() != peers.primary_peer_id()) {
            self.palette = None;
        }
        let runner = self.palette.get_or_insert_with(|| {
            let model = ShellModel::zero(peers);
            // The session's kept history, read for real (the sync read misses on the Worker arm); a no-op once answered.
            crate::shell::windowing::window_hydration::spawn_hydration(model.durable_read(peers));
            PaletteRunner { model, watch: WindowWatch::new() }
        });
        runner.model.handle_submit(line, peers, SHELL_ZERO_ID, runner.watch.flag());
        // Kept, as a Shell window's is: the line is in the session's history after a reload.
        runner.model.save_state(peers);
        runner.watch.take_dirty(); // shown below; an async result marks it again
        let follow = navigations(runner.model.drain_pending_actions(), peers.primary_peer_id());
        let rows = last_run(&runner.model.render_output().scrollback);
        let close = !follow.is_empty() && !failed(&rows);
        tracing::info!(line, follow = follow.len(), close, "palette: ran");
        if let Some(dom) = self.dom.as_ref() {
            dom.action_sink().extend(follow);
            dom.palette_show(&rows, close);
            (dom.repaint_handle())();
        }
    }

    /// The palette opened: read what its peer has installed, by binding — the SDK's composition read
    /// (`DispatchHandle::discover_handler_bindings`, both arms; never the manifest's `pattern`), called directly
    /// through [`act`] as AGENTS.md's road says. Off the render path: once per open, and the face marks what lands.
    /// A failed read marks nothing, which is what an unread one does.
    pub(super) fn palette_read_composition(&mut self) {
        let Some(dom) = self.dom.as_ref() else { return };
        let peer = self.peer_manager.primary_peer_id().to_string();
        let Some(d) = self.peer_manager.dispatch_handle(&peer) else { return };
        let face = dom.palette_face();
        act(DispatchHandle::discover_handler_bindings(&d), move |read: Result<Vec<(String, entity_sdk::HandlerInfo)>, _>| match read {
            Ok(bindings) => face.set_bound(bindings.into_iter().map(|(binding, _)| binding).collect()),
            Err(e) => tracing::warn!(peer, error = %e, "palette: composition unread; nothing marked"),
        });
    }

    /// Per frame: an async verb's result shows when it lands, its follow-ups are queued, and a `meet` started
    /// from the palette keeps moving. One atomic check and a `None` when the palette has run nothing.
    pub(super) fn palette_tick(&mut self) {
        let Some(runner) = self.palette.as_ref() else { return };
        runner.model.pump_meet(&self.peer_manager, &runner.watch.flag());
        if !runner.watch.take_dirty() {
            return;
        }
        let follow = navigations(runner.model.drain_pending_actions(), self.peer_manager.primary_peer_id());
        let rows = last_run(&runner.model.render_output().scrollback);
        if let Some(dom) = self.dom.as_ref() {
            dom.action_sink().extend(follow);
            dom.palette_show(&rows, false);
        }
    }
}
