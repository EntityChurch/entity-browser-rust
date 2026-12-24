//! **Builds** — what a host built and ran (`B-381`, arch `-15-q` BR-15q-3): the runner it offers,
//! every run, failed ones too, each with the settings it ran under, and for a run's output the
//! records about it, grouped by key (PACKAGE A4-1–A4-3, A5-1, A6-3).
//!
//! ⭐ **Every read is a typed op in `entity_sdk_workload`, the SAME the `workload` verb calls**
//! (`client::{offered, instances, runs, records_about}`, `review::{read, by_key}`), made as the
//! system peer over its dispatch handle, against the host the person picked: this device, a native
//! peer it manages, or a peer it is connected to.
//!
//! ⛔ **Judges nothing** (A5-1): no record is *trusted* or *verified*; every record is shown whatever
//! its settings (A4-1); two outputs under one key read as *not deterministic under this key, or an
//! input went unnamed* (A4-2), never as a dispute between builders; `hermetic: false` is shown as it
//! is; and an absent setting is *not stated*, never `false` (A6-3).
//!
//! Another peer's runs change with no signal here: Refresh reads them again (S5). The window holds
//! only what it was answered, and which host and run were picked (`D29`: a working copy of answers).
//!
//! Starting a build is not here yet (BR-15q-2): the op is `client::apply_job` with what
//! `client::supply_stack` supplies, and the repository-manifest road waits on arch.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use entity_hash::Hash;
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_dispatch::op_error::OpError;
use entity_sdk_workload::client::{self, HostRun, Recorded};
use entity_sdk_workload::records::{Offered, ENV_CONTAINER};
use entity_sdk_workload::review::{self, UnderKey};

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::{DirtyFlag, WindowWatch};
use crate::shell::action::Action;
use crate::shell::views::repos::Whose;
use crate::shell::windowing::act::act;
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

/// The durable spawn/lookup key.
pub const TYPE_NAME: &str = "Builds"; // i18n-ignore — identity key; display via window.builds

/// Whose builds. `value`: a peer id.
pub const HOST_EVENT: &str = "builds_host";
/// Open a run. `value`: its path, or `""` to close it.
pub const RUN_EVENT: &str = "builds_run";
/// Read everything shown again (another peer's runs change with no signal here).
pub const REFRESH_EVENT: &str = "builds_refresh";

/// One answer, as the window holds it: the four states a list surface draws (S5), with a refusal
/// apart from a failure, so *not shared* is never drawn as *nothing there*.
#[derive(Debug, Clone, PartialEq)]
pub enum Load<T> {
    Loading,
    Ready(T),
    /// The host answered `403`: it does not let this peer read it.
    Refused,
    Failed(String),
}

impl<T> Load<T> {
    fn of(read: Result<T, OpError>) -> Load<T> {
        match read {
            Ok(v) => Load::Ready(v),
            Err(e) if e.status() == Some(403) => Load::Refused,
            Err(e) => Load::Failed(e.to_string()),
        }
    }
}

/// One run, where it is bound and the instance it is a run of (`client::host_runs`).
pub type RunRow = HostRun;

/// The records about one output: grouped by key (§2.5), and each one that could not be read, by
/// where it is bound and why (A4-1: never dropped in silence).
#[derive(Debug, Clone, PartialEq)]
pub struct Records {
    pub keys: Vec<UnderKey>,
    pub unreadable: Vec<(String, String)>,
}

/// The run open: which, and the records about each of its outputs, by output name.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenRun {
    pub at: String,
    pub records: BTreeMap<String, Load<Records>>,
}

pub struct State {
    pub host: String,
    pub runner: Load<Option<Offered>>,
    pub runs: Load<Vec<RunRow>>,
    pub open: Option<OpenRun>,
}

impl State {
    /// The open run's row, while the list still holds it.
    pub fn open_row(&self) -> Option<(&OpenRun, &RunRow)> {
        let open = self.open.as_ref()?;
        match &self.runs {
            Load::Ready(rows) => rows.iter().find(|r| r.at == open.at).map(|r| (open, r)),
            _ => None,
        }
    }
}

pub struct BuildsWindow {
    window_id: WindowId,
    /// The system peer: the reader every read is made as.
    peer_id: String,
    watch: WindowWatch,
    state: Rc<RefCell<State>>,
}

/// ⭐ **Whose builds this window can show**: the hosts the Repositories window offers that are read
/// live, since a run is read through its host's handlers. Derived, never kept.
pub fn hosts(peers: &Peers, system_pid: &str) -> Vec<(String, Whose)> {
    hosts_of(crate::shell::views::repos::publishers(peers, system_pid))
}

fn hosts_of(publishers: Vec<(String, Whose)>) -> Vec<(String, Whose)> {
    publishers.into_iter().filter(|(_, w)| *w != Whose::Published).collect()
}

/// The host a new window opens on: the first native peer this device manages, which is where
/// builds run, and this device when it manages none.
pub fn first_host(hosts: &[(String, Whose)], system_pid: &str) -> String {
    hosts
        .iter()
        .find(|(_, w)| *w == Whose::NativePeer)
        .map(|(p, _)| p.clone())
        .unwrap_or_else(|| system_pid.to_string())
}

/// What the records about an output are evidence of: each read (`review::read`), grouped by key, and
/// each that could not be read kept with its reason.
pub fn reviewed(recorded: &[Recorded]) -> Records {
    let mut read = Vec::new();
    let mut unreadable = Vec::new();
    for r in recorded {
        match review::read(r) {
            Ok(p) => read.push(p),
            Err(why) => unreadable.push((r.at.clone(), why)),
        }
    }
    Records { keys: review::by_key(read), unreadable }
}

impl BuildsWindow {
    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, _peer_id, pm| {
                let sys = pm.system_peer_id().to_string();
                let host = first_host(&hosts(pm, &sys), &sys);
                let mut window = BuildsWindow {
                    window_id: id,
                    peer_id: sys.clone(),
                    watch: WindowWatch::new(),
                    state: Rc::new(RefCell::new(State {
                        host,
                        runner: Load::Loading,
                        runs: Load::Loading,
                        open: None,
                    })),
                };
                // The hosts the picker offers come and go: the native peers this device manages by
                // their ledger, the connected ones by the connections record. Primed here, so the
                // read answers on the Worker arm too (`D27`).
                pm.watch_prefix(
                    &mut window.watch,
                    &sys,
                    crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys),
                );
                pm.watch_prefix(
                    &mut window.watch,
                    &sys,
                    crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys),
                );
                window.load(pm);
                Box::new(window)
            },
        }
    }

    /// The runner the host offers and every run it keeps; a run left open is read again with them.
    fn load(&mut self, peers: &Peers) {
        let (host, opened) = {
            let mut s = self.state.borrow_mut();
            s.runner = Load::Loading;
            s.runs = Load::Loading;
            (s.host.clone(), s.open.as_ref().map(|o| o.at.clone()))
        };
        self.watch.mark_dirty();
        let Some(d) = self.road(peers) else {
            let mut s = self.state.borrow_mut();
            let why = crate::i18n::t("builds.no_road", &[]);
            s.runner = Load::Failed(why.clone());
            s.runs = Load::Failed(why);
            return;
        };
        let (state, dirty) = (self.state.clone(), self.watch.flag());
        // While the list is read again, the open run shows nothing stale.
        if opened.is_some() {
            if let Some(o) = self.state.borrow_mut().open.as_mut() {
                o.records.clear();
            }
        }
        {
            let (d, host, state, dirty) = (d.clone(), host.clone(), state.clone(), dirty.clone());
            let asked = host.clone();
            act(
                async move { client::offered(&d, &asked, ENV_CONTAINER).await },
                move |read| {
                    let mut s = state.borrow_mut();
                    if s.host == host {
                        s.runner = Load::of(read);
                    }
                    dirty.mark();
                },
            );
        }
        let (read_host, read_d) = (host.clone(), d.clone());
        act(
            async move { client::host_runs(&read_d, &read_host).await },
            move |read| {
                if state.borrow().host != host {
                    return;
                }
                state.borrow_mut().runs = Load::of(read);
                // A run left open is read again from the list just answered.
                if let Some(at) = opened {
                    open_and_read(&d, &host, at, &state, &dirty);
                }
                dirty.mark();
            },
        );
    }

    fn pick(&mut self, peers: &Peers, host: &str) {
        {
            let mut s = self.state.borrow_mut();
            if s.host == host {
                return;
            }
            s.host = host.to_string();
            s.open = None;
        }
        self.load(peers);
    }

    /// The road every read takes: the system peer's dispatch handle, made as that peer.
    fn road(&self, peers: &Peers) -> Option<DispatchHandle> {
        peers.dispatch_handle(&self.peer_id)
    }

    /// Open the run at `at` and read the records about each of its outputs from the host.
    fn open_run(&mut self, peers: &Peers, at: String) {
        let Some(d) = self.road(peers) else { return };
        let host = self.state.borrow().host.clone();
        open_and_read(&d, &host, at, &self.state, &self.watch.flag());
    }
}

/// Open the run at `at` as the list holds it, and read the records about each of its outputs from
/// `host`. A run the list no longer holds stays open with nothing to read: the renderer says so.
fn open_and_read(
    d: &DispatchHandle,
    host: &str,
    at: String,
    state: &Rc<RefCell<State>>,
    dirty: &DirtyFlag,
) {
    let outputs: Vec<(String, Hash)> = match &state.borrow().runs {
        Load::Ready(rows) => rows
            .iter()
            .find(|r| r.at == at)
            .map(|r| r.run.outputs.iter().map(|(n, h)| (n.clone(), *h)).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    state.borrow_mut().open = Some(OpenRun {
        at: at.clone(),
        records: outputs.iter().map(|(n, _)| (n.clone(), Load::Loading)).collect(),
    });
    dirty.mark();
    for (name, output) in outputs {
        let (d, host, at, state, dirty) =
            (d.clone(), host.to_string(), at.clone(), state.clone(), dirty.clone());
        let asked = host.clone();
        act(
            async move { client::records_about(&d, &asked, &output).await },
            move |read| {
                let mut s = state.borrow_mut();
                if s.host == host {
                    if let Some(open) = s.open.as_mut().filter(|o| o.at == at) {
                        open.records.insert(name, Load::of(read.map(|r| reviewed(&r))));
                    }
                }
                dirty.mark();
            },
        );
    }
}

impl WindowView for BuildsWindow {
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
            HOST_EVENT => self.pick(peers, value),
            RUN_EVENT if value.is_empty() => {
                self.state.borrow_mut().open = None;
                self.watch.mark_dirty();
            }
            RUN_EVENT => self.open_run(peers, value.clone()),
            REFRESH_EVENT => self.load(peers),
            _ => {}
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        let hosts = hosts(peers, &self.peer_id);
        let name = |pid: &str| crate::shell::views::display_name(peers, pid);
        crate::shell::dom::builds::render(container, ctx, &self.state.borrow(), &hosts, &name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run is read through its host's handlers, so a host read only from its publication is not
    /// offered; the first native peer is where a new window opens.
    #[test]
    fn hosts_are_the_live_ones_and_a_window_opens_on_the_native_peer() {
        let hosts = hosts_of(vec![
            ("me".into(), Whose::ThisDevice),
            ("B".into(), Whose::NativePeer),
            ("C".into(), Whose::Connected),
            ("P".into(), Whose::Published),
        ]);
        assert_eq!(hosts.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), vec!["me", "B", "C"]);
        assert_eq!(first_host(&hosts, "me"), "B");
        assert_eq!(first_host(&hosts[..1], "me"), "me", "no native peer: this device");
    }

    /// *Not shared* is never *nothing there* (S5): a `403` is a refusal, any other error a failure.
    #[test]
    fn a_refusal_is_not_a_failure_and_neither_is_empty() {
        let refused: Load<Vec<RunRow>> = Load::of(Err(OpError::Answered { status: 403, code: None, message: None }));
        assert_eq!(refused, Load::Refused);
        let failed: Load<Vec<RunRow>> = Load::of(Err(OpError::Answered { status: 500, code: None, message: None }));
        assert!(matches!(failed, Load::Failed(_)));
        assert_eq!(Load::of(Ok(Vec::<RunRow>::new())), Load::Ready(Vec::new()));
    }

    /// A4-1: a record that cannot be read is kept with its reason, never dropped.
    #[test]
    fn a_record_that_cannot_be_read_is_kept_with_its_reason() {
        use entity_attestation::AttestationData;
        // No `kind`, no `request`: not a build record this reader can read.
        let statement = AttestationData {
            attested: Hash::compute("test", b"out"),
            attesting: Hash::compute("test", b"party"),
            properties: Vec::new(),
            supersedes: None,
            not_before: None,
            expires_at: None,
        };
        let r = Recorded { at: "/B/app/builds/provenance/x/1".into(), hash: Hash::compute("test", b"r"), statement };
        let read = reviewed(&[r]);
        assert!(read.keys.is_empty());
        assert_eq!(read.unreadable.len(), 1);
        assert_eq!(read.unreadable[0].0, "/B/app/builds/provenance/x/1");
    }

    #[test]
    fn window_type_is_system_scoped() {
        assert_eq!(BuildsWindow::window_type().scope, crate::shell::windowing::window::WindowScope::System);
    }
}
