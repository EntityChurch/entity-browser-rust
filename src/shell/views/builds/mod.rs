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
//! ⭐ **A run open shows what was built, not hashes**: each output's files, read from the bundle the
//! host holds (`client::held_files`, FILE-BUNDLE §2.3), and each input as the repository version it
//! was (`entity_sdk_repos::build::built_from`: a build's instance is its repository's `{H}`). The
//! hashes, settings and records stay, under *Details*.
//!
//! ⭐ **What a run printed and what it made are read through the run** (`entity_sdk_builds_handler`,
//! the SAME `run_bytes` the `workload log` / `workload cat` verbs call): the host serves a blob only
//! when the run it kept names it — its log, a file in one of its outputs — to a peer granted the run.
//! The log is read when a run opens; a file only when the person asks to see or save it.
//!
//! ⭐ **A run still going is read as it prints** (WORKLOAD §3.6, `client::read_live_log`, the SAME
//! read `workload log <run> <from>` makes): its live log is read again every [`LIVE_EVERY_MS`] from
//! the next page while the run is open, and when it says *ended* the list is read again, so the
//! run opens as it ended — its whole log, its outputs. A host that writes no live log is said so.
//! **While any run is going, the list is read again every [`LIST_EVERY_MS`]**, so the next step of a
//! build appears without Refresh; each loop ends with the window, the host, or the last run going.
//!
//! ⭐ **A build is followed, not hunted for** (operator 12-16 (i): *"I was trying to watch the output
//! … nothing showed up"*). While nothing is open the window opens the newest run going, and when the
//! run it follows ends it opens the next step's; opening or closing a run by hand stops that, Refresh
//! starts it again. A press of **Build** in the Repositories window ([`pressed`]) makes an open window
//! on that host read the list until the new run appears, since `build::start` applies the first step
//! only after it has read the version. A run is named by its repository and step ([`step_of`]), never
//! by its instance's id (`entity-browser-rust-deps` read as a new project).
//!
//! ⭐ **A host this page does not reach is read from its publication** (BLD-3, `B-407` BR-18d-4;
//! `entity_sdk_builds_handler::published`, the same answers from the host's signed root and content
//! route): the runs it published, the records about each output, an output's files, *Show* and
//! *Save*. A publication carries only ended runs, under their repository's `{H}` with no step, and
//! says nothing of a runner or of where an input came from: the window says so, and a walk that
//! stopped short says it did.
//!
//! ⭐ **Aimed by a link** (`entity+ref://{builder}/app/builds/…`, the `open_target` row): at a kept run,
//! or at a `build-provenance` record (`provenance/{P_hex}/{a_hex}`, the link a release's download
//! prints, arch `-21-e` §2), which opens the run that made P (`published::runs_that_made`), live or
//! published. None there is said, never an empty window.
//!
//! Another peer's runs change with no signal here: Refresh reads them again (S5). The window holds
//! only what it was answered, and which host and run were picked (`D29`: a working copy of answers).
//! Starting a build is the Repositories window's (**Build**, `entity_sdk_repos::build::start`).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use entity_hash::Hash;
use entity_local_files::BundleEntry;
use entity_sdk_content_handler::client::ClosureMiss;
use entity_sdk_dispatch::dispatch_handle::{delay_ms, DispatchHandle};
use entity_sdk_dispatch::op_error::OpError;
use entity_sdk_builds_handler::published::{self, Pointed};
use entity_sdk_repos::build::{self, BuiltFrom};
use entity_sdk_repos::source::{Published, Source};
use entity_sdk_repos::create::RepoActError;
use entity_sdk_workload::client::{self, HostRun, LogRead, Recorded};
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
/// Open or close the open run's *Details*.
pub const DETAILS_EVENT: &str = "builds_details";
/// Show a file of the open run's output, or close it. `value`: [`file_value`].
pub const SHOW_FILE_EVENT: &str = "builds_show_file";
/// Save a file of the open run's output as a download. `value`: [`file_value`].
pub const SAVE_FILE_EVENT: &str = "builds_save_file";

/// Draw more of an output's file list (`B-413`). `value`: the output's name.
pub const MORE_FILES_EVENT: &str = "builds_more_files";

/// Draw more of the run list (12-21: *"almost anything that's not paged needs to be paged"*). A
/// host keeps every run it was asked for, so the list only grows.
pub const MORE_RUNS_EVENT: &str = "builds_more_runs";

/// The run list's name in [`State::pages`]. An output's file list is paged by the output's name in
/// [`OpenRun::pages`] (`B-413`: the release build's *dependencies* output holds hundreds of files).
pub const RUNS_LIST: &str = "runs";

/// The value a file's buttons carry: `{output}/{path}`, the path `""` for an output that is one file.
/// An output's name is a mount's, which holds no `/`.
pub fn file_value(output: &str, rel: &str) -> String {
    format!("{output}/{rel}")
}

fn parse_file_value(value: &str) -> Option<(String, String)> {
    value.split_once('/').map(|(o, r)| (o.to_string(), r.to_string()))
}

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

    /// [`Load::of`] for a repository read, whose refusal carries its status the same way.
    fn of_repo(read: Result<T, RepoActError>) -> Load<T> {
        match read {
            Ok(v) => Load::Ready(v),
            Err(RepoActError::Refused { status: 403, .. }) => Load::Refused,
            Err(e) => Load::Failed(e.to_string()),
        }
    }

    /// [`Load::of`] for a byte read through the run, whose refusal is the holder's status.
    fn of_bytes(read: Result<T, ClosureMiss>) -> Load<T> {
        match read {
            Ok(v) => Load::Ready(v),
            Err(ClosureMiss::Refused { status: 403, .. }) => Load::Refused,
            Err(e) => Load::Failed(e.to_string()),
        }
    }
}

/// Bytes as a person reads them: text, or how many there are when they are not text.
#[derive(Debug, Clone, PartialEq)]
pub enum Text {
    Text(String),
    NotText(usize),
}

impl Text {
    pub fn of(bytes: Vec<u8>) -> Text {
        match String::from_utf8(bytes) {
            Ok(s) => Text::Text(s),
            Err(e) => Text::NotText(e.into_bytes().len()),
        }
    }
}

/// The file shown under its output: which, and what it reads as.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub output: String,
    pub rel: String,
    pub text: Load<Text>,
}

/// How many versions of a repository are read to find which one a run was handed: each is one
/// version read (`version_of`'s cost), and a build is nearly always of a recent version.
pub const LOOK_AT: usize = 20;

/// How often an open run still going has its live log read again.
pub const LIVE_EVERY_MS: u32 = 1000;
/// How often the list is read again while any run on it is going.
pub const LIST_EVERY_MS: u32 = 3000;
/// How many list reads a press of **Build** buys while no run of it is going yet ([`pressed`]):
/// [`LIST_EVERY_MS`] apart, half a minute.
pub const EXPECT_READS: u32 = 10;

thread_local! {
    /// The last press of **Build** in this tab: how many there have been, and on which host.
    static PRESSES: RefCell<(u64, String)> = const { RefCell::new((0, String::new())) };
    /// The last build a press started: how many, on which host, and its record's path ([`started`]).
    static STARTED: RefCell<(u64, String, String)> = const { RefCell::new((0, String::new(), String::new())) };
}

/// ⭐ **A press started the build whose record is at `at` on `host`** (`app/builds/started/{id}`): an
/// open Builds window on that host follows the record while it is walking, not a fixed number of
/// reads (`B-406`). A step can wait minutes before its first run — its image built on a machine that
/// never built it — and the window stopped looking after half a minute (measured on a fresh store,
/// 12-18 (d): sixteen minutes of *no runs yet*).
pub fn started(host: &str, at: &str) {
    STARTED.with(|b| {
        let mut b = b.borrow_mut();
        b.0 += 1;
        b.1 = host.to_string();
        b.2 = at.to_string();
    });
}

fn last_started() -> (u64, String, String) {
    STARTED.with(|b| b.borrow().clone())
}

/// **Build was pressed for `host`** (the Repositories window): an open Builds window on it reads the
/// list again until the build's first run appears, then follows it.
pub fn pressed(host: &str) {
    PRESSES.with(|p| {
        let mut p = p.borrow_mut();
        p.0 += 1;
        p.1 = host.to_string();
    });
}

fn last_press() -> (u64, String) {
    PRESSES.with(|p| p.borrow().clone())
}

/// ⭐ **Which repository and step a run's instance is** (`entity_sdk_repos::build::instance_of`:
/// `{H}/{step}`, WORKLOAD 23.1's group the repository's `{H}`; the step of a build file of one,
/// `build`, is not said). A run kept before builds were grouped is `{H}`, or `{H}-{step}`: the
/// longest key `repos` holds that the instance is, or begins with followed by `-`. `None`: not a
/// repository's build.
pub fn step_of<'a>(instance: &str, repos: &'a [(String, String)]) -> Option<(&'a str, Option<String>)> {
    if let Some((h, step)) = instance.split_once('/') {
        let (_, name) = repos.iter().find(|(id, _)| id == h)?;
        let step = (step != entity_sdk_workload::manifest::ONE_STEP).then(|| step.to_string());
        return Some((name.as_str(), step));
    }
    repos
        .iter()
        .filter_map(|(id, name)| {
            if instance == id {
                Some((id.len(), name.as_str(), None))
            } else {
                let step = instance.strip_prefix(id.as_str())?.strip_prefix('-')?;
                (!step.is_empty()).then(|| (id.len(), name.as_str(), Some(step.to_string())))
            }
        })
        .max_by_key(|(n, _, _)| *n)
        .map(|(_, name, step)| (name, step))
}

/// The run to follow: the newest still going.
pub fn newest_going(rows: &[RunRow]) -> Option<&RunRow> {
    rows.iter().filter(|r| going(&r.run)).max_by_key(|r| r.run.started_at)
}

/// How much of a live log the window holds for scrolling back; the whole of it is the run's once it
/// has ended, so a person loses nothing past this but the wait.
pub const LIVE_HOLD: usize = 512 * 1024;

/// A run is going: its record says it has not ended (WORKLOAD §3.6 `state`).
pub fn going(run: &entity_sdk_workload::records::Run) -> bool {
    run.state == "starting" || run.state == "running"
}

/// What a run still going has printed so far, as read from its live log.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LiveText {
    /// The last [`LIVE_HOLD`] bytes read, in order.
    pub bytes: Vec<u8>,
    /// The page to read from next.
    pub next: u64,
    /// Output this window does not hold: the host dropped it before it was read, or it is older
    /// than [`LIVE_HOLD`].
    pub missed: bool,
}

impl LiveText {
    /// Take one read's pages; keep the last [`LIVE_HOLD`] bytes.
    pub fn take(&mut self, read: &LogRead, from: u64) {
        self.bytes.extend(read.bytes());
        self.next = read.next_page(from);
        self.missed |= read.missed;
        if self.bytes.len() > LIVE_HOLD {
            let cut = self.bytes.len() - LIVE_HOLD;
            self.bytes.drain(..cut);
            self.missed = true;
        }
    }
}

/// An output's files as the host holds them, path → entry; `""` alone when the output is one file
/// or link. `None`: the host holds no bundle by the output's name (§2.3 obliges it to while it names
/// it, so this is said, never drawn as an empty output).
pub type Files = Option<BTreeMap<String, BundleEntry>>;

/// One run, where it is bound and the instance it is a run of (`client::host_runs`).
pub type RunRow = HostRun;

/// The records about one output: grouped by key (§2.5), and each one that could not be read, by
/// where it is bound and why (A4-1: never dropped in silence).
#[derive(Debug, Clone, PartialEq)]
pub struct Records {
    pub keys: Vec<UnderKey>,
    pub unreadable: Vec<(String, String)>,
}

/// The run open: which, and per output its files and the records about it, per input what it was.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenRun {
    pub at: String,
    pub records: BTreeMap<String, Load<Records>>,
    /// By output name.
    pub files: BTreeMap<String, Load<Files>>,
    /// By input name, read in one go: the version built says where each further input came from.
    pub origins: Load<BTreeMap<String, BuiltFrom>>,
    /// What the run printed: `None` while it is still going (nothing is kept to read yet) or when it
    /// kept no log.
    pub log: Option<Load<Text>>,
    /// What a run still going has printed so far: `None` for a run that has ended; `Ready(None)`
    /// where its host writes no live log.
    pub live: Option<Load<Option<LiveText>>>,
    /// Which opening this is: a live log read for an earlier one lands nowhere, and stops.
    pub opening: u64,
    /// The file the person asked to see.
    pub shown: Option<Shown>,
    /// A save the host did not answer, `(output, rel, why)`: said under the file's row (S10).
    pub save_failed: Option<(String, String, String)>,
    /// By output name: how many of its files are drawn (`crate::shell::views::paging`).
    pub pages: crate::shell::views::paging::Pages,
    /// The file being read to be saved, `(output, rel)`: said while it reads, since a large one takes
    /// a while and nothing else shows it (operator, 12-17: a 123 MB save, *"super slow, super clunky"*).
    pub saving: Option<(String, String)>,
}

thread_local! {
    static OPENINGS: Cell<u64> = const { Cell::new(0) };
}

fn next_opening() -> u64 {
    OPENINGS.with(|n| {
        n.set(n.get() + 1);
        n.get()
    })
}

impl OpenRun {
    fn reading(at: &str) -> OpenRun {
        OpenRun {
            at: at.to_string(),
            records: BTreeMap::new(),
            files: BTreeMap::new(),
            origins: Load::Loading,
            log: None,
            live: None,
            opening: next_opening(),
            shown: None,
            save_failed: None,
            saving: None,
            pages: Default::default(),
        }
    }

    /// The blob of the file at `rel` in `output`, as the host's held entries name it.
    pub fn content_of(&self, output: &str, rel: &str) -> Option<Hash> {
        match self.files.get(output)? {
            Load::Ready(Some(entries)) => match entries.get(rel)? {
                BundleEntry::File { content, .. } => Some(*content),
                _ => None,
            },
            _ => None,
        }
    }
}

pub struct State {
    pub host: String,
    pub runner: Load<Option<Offered>>,
    pub runs: Load<Vec<RunRow>>,
    pub open: Option<OpenRun>,
    /// **Is the open run's *Details* open?** Held here, not in a native `<details>`: one snapped
    /// shut under the person reading it while this window still tore down on every answer (operator,
    /// 12-16). It redraws in place now; the model-held bool also holds under a teardown (`?morph=0`). Kept across runs and Refresh: it says how
    /// this person reads a run, not which run.
    pub details_open: bool,
    /// The list is being read again while a run on it is going ([`watch_list`]).
    pub watching: bool,
    /// The host's repositories, `({H}, name)`, so a run is named by its repository and step
    /// ([`step_of`]); empty while unread or unreadable, and a run is then named by its instance.
    pub repos: Vec<(String, String)>,
    /// **The window follows the build**: it opens the newest run going, and the next step's when the
    /// one open ends. Off once a run is opened or closed by hand; Refresh turns it on again.
    pub follow: bool,
    /// List reads left while a press of **Build** has no run going yet ([`EXPECT_READS`]).
    pub expect: u32,
    /// ⭐ The build a press started on this host, followed while its record says it is walking
    /// ([`started`]): its record's path, and the record as last read.
    pub build_at: Option<String>,
    pub build: Option<entity_sdk_builds_handler::Started>,
    /// How much of the run list is drawn ([`RUNS_LIST`]).
    pub pages: crate::shell::views::paging::Pages,
    /// ⭐ **Read from the host's publication at this origin** (BLD-3): the host is not reached live.
    pub origin: Option<String>,
    /// The publication's walk stopped short: there are more runs than the list shows (`AP83`).
    pub partial: bool,
    /// What a link pointed at, opened once the list is read ([`aimed_run`]).
    pub aimed: Option<Pointed>,
    /// The link pointed at a run the list does not hold: said, never an empty window.
    pub aim_missed: bool,
}

impl State {
    /// A window on `host`, nothing read yet, following the build.
    pub fn on(host: String) -> State {
        State {
            host,
            runner: Load::Loading,
            runs: Load::Loading,
            open: None,
            details_open: false,
            watching: false,
            repos: Vec::new(),
            follow: true,
            expect: 0,
            build_at: None,
            build: None,
            origin: None,
            partial: false,
            aimed: None,
            aim_missed: false,
            pages: Default::default(),
        }
    }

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
    /// The last press of **Build** this window has answered ([`pressed`]).
    seen_press: u64,
    /// The last build started this window has answered ([`started`]).
    seen_started: u64,
    /// ⭐ The grant this page held on the host when the window last read it (`grant_follower`): a
    /// changed one reads again (AUDIT-2026-12-17-a).
    seen_grant: Option<String>,
    /// The person picked the host; until then the window follows the first native peer it manages.
    picked: bool,
}

/// ⭐ **Whose builds this window can show**: the hosts the Repositories window offers, live or read
/// from their publication (BLD-3). Derived, never kept.
pub fn hosts(peers: &Peers, system_pid: &str) -> Vec<(String, Whose)> {
    crate::shell::views::repos::publishers(peers, system_pid)
}

/// The host a new window opens on: the first native peer this device manages, which is where
/// builds run; else **the peer this origin serves** (`here`, `repos::served_here`), whose published
/// builds a visitor came for (`B-450`: the operator's Builds *"just doesn't show anything"* — it
/// opened on the visitor's own browser); and this device when there is neither.
pub fn first_host(hosts: &[(String, Whose)], system_pid: &str, here: Option<&str>) -> String {
    hosts
        .iter()
        .find(|(_, w)| *w == Whose::NativePeer)
        .or_else(|| hosts.iter().find(|(p, _)| Some(p.as_str()) == here))
        .map(|(p, _)| p.clone())
        .unwrap_or_else(|| system_pid.to_string())
}

/// ⭐ **Where `host` is read from**: `None` live, when this page reaches it; else the origin its
/// publication is served at (DX §6.2's order, as [`BuildsWindow::pick`] and the Repositories window
/// pick). A window that opens on a published host takes the same road (`B-450`: it opened live on
/// the peer served here, and its runs sat on *Loading…*).
pub fn origin_of(peers: &Peers, system_pid: &str, host: &str) -> Option<String> {
    let live = hosts(peers, system_pid).iter().any(|(p, w)| p == host && *w != Whose::Published);
    (!live).then(|| crate::domain::content_site::origins::get_origin(peers, system_pid, host)).flatten()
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
                let host = first_host(&hosts(pm, &sys), &sys, crate::shell::views::repos::served_here(pm, &sys).as_deref());
                let origin = origin_of(pm, &sys, &host);
                let pressed_here = last_press().0 > 0 && last_press().1 == host;
                let seen_grant = crate::adapters::connectivity::grant_follower::held_token(pm, &sys, &host);
                let mut window = BuildsWindow {
                    window_id: id,
                    peer_id: sys.clone(),
                    watch: WindowWatch::new(),
                    state: Rc::new(RefCell::new(State { origin, ..State::on(host) })),
                    seen_press: last_press().0,
                    seen_started: last_started().0,
                    seen_grant,
                    picked: false,
                };
                // Opened after a press (the Repositories window's *Open Builds*): watch for its runs.
                if pressed_here {
                    window.state.borrow_mut().expect = EXPECT_READS;
                }
                // …and follows the build that press started, when its answer has landed already.
                let (n, on, at) = last_started();
                if n > 0 && on == window.state.borrow().host {
                    window.state.borrow_mut().build_at = Some(at);
                }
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
                // …and what this page holds on each: a changed grant reads again (`tick`).
                pm.watch_prefix(&mut window.watch, &sys, crate::app_paths::held_grants_prefix(crate::app_paths::APP_ID, &sys));
                window.load(pm);
                // A publisher known only from the deployment is named by its registry (`B-450`).
                let dirty = window.watch.flag();
                crate::shell::registry_names::start_pass(pm, Some(id), move || dirty.mark());
                Box::new(window)
            },
        }
    }

    /// The runner the host offers and every run it keeps; a run left open is read again with them.
    fn load(&mut self, peers: &Peers) {
        if self.state.borrow().origin.is_some() {
            return self.load_published(peers);
        }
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
                *o = OpenRun::reading(&o.at);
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
        {
            let (d, host, state, dirty) = (d.clone(), host.clone(), state.clone(), dirty.clone());
            let src = entity_sdk_repos::source::Source::Live(entity_sdk_repos::live::source(&d, &host));
            let of = host.clone();
            act(
                async move { entity_sdk_repos::kept::subjects(&src, &of).await },
                move |read| {
                    let mut s = state.borrow_mut();
                    if s.host == host {
                        // A build's instance is its repository's `{H}` (BUILD-FILE Am. 6 §15.1).
                        s.repos = read.into_iter().map(|(h, repo)| (h, repo.name)).collect();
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
                // What a link pointed at, else a run left open, is read from the list just answered.
                let aimed = aimed_run(&mut state.borrow_mut());
                if let Some(at) = aimed.or(opened) {
                    open_and_read(&d, &host, at, &state, &dirty);
                }
                follow_build(&d, &host, &state, &dirty);
                watch_list(&d, &host, &state, &dirty);
                dirty.mark();
            },
        );
    }

    /// ⭐ **Follow what this page may do** (AUDIT-2026-12-17-a), from its own tree, every frame:
    /// a window that opened on this device because no native peer was managed yet moves to the first
    /// one once it is (unless the person picked); and a changed grant on the host reads the host again.
    /// The operator's browser, 12-17: given full access after it connected, its Builds window stayed on
    /// the browser itself, saying it could not read.
    fn follow_grants(&mut self, peers: &Peers) {
        let host = self.state.borrow().host.clone();
        if !self.picked && host == self.peer_id {
            let here = crate::shell::views::repos::served_here(peers, &self.peer_id);
            let first = first_host(&hosts(peers, &self.peer_id), &self.peer_id, here.as_deref());
            if first != host {
                self.seen_grant = crate::adapters::connectivity::grant_follower::held_token(peers, &self.peer_id, &first);
                return self.pick(peers, &first);
            }
        }
        let held = crate::adapters::connectivity::grant_follower::held_token(peers, &self.peer_id, &host);
        if held != self.seen_grant {
            self.seen_grant = held;
            self.load(peers);
        }
    }

    /// **Show `host`'s builds**: live when this page reaches it, else from its publication (DX §6.2's
    /// order, as the Repositories window picks), else live anyway, so the refusal says why.
    fn pick(&mut self, peers: &Peers, host: &str) {
        if self.state.borrow().host == host {
            return;
        }
        let origin = origin_of(peers, &self.peer_id, host);
        let no_road = origin.is_none() && !hosts(peers, &self.peer_id).iter().any(|(p, w)| p == host && *w != Whose::Published);
        {
            let mut s = self.state.borrow_mut();
            s.host = host.to_string();
            s.origin = origin;
            s.open = None;
            s.repos = Vec::new();
            s.follow = true;
            s.partial = false;
            s.build_at = None;
            s.build = None;
            // ⛔ No road is said at once, never *Loading…* (arch `-23-b` BR-23b-2; the Repositories window's rule).
            if no_road {
                let why = crate::i18n::t("builds.no_road_to", &[("peer", &crate::shell::views::display_name(peers, host))]);
                s.runner = Load::Failed(why.clone());
                s.runs = Load::Failed(why);
            }
        }
        if no_road {
            self.watch.mark_dirty();
            return;
        }
        self.load(peers);
    }

    /// ⭐ **The host's publication**, when the window reads it from there; `None` when it reads live.
    /// A publisher whose id does not carry its key cannot be read from one, and the list says why.
    fn publication(&self, peers: &Peers) -> Option<Result<Published, String>> {
        let (host, origin) = {
            let s = self.state.borrow();
            (s.host.clone(), s.origin.clone()?)
        };
        let Some(bin) = entity_sdk_port::port::HostPeer::bytes(&peers.folder_peer(&self.peer_id)) else {
            return Some(Err(crate::i18n::t("builds.no_road", &[])));
        };
        Some(Published::new(&origin, &host, bin))
    }

    /// ⭐ **Every run the host published, and its repositories**, from its publication (BLD-3). Nothing
    /// there is going, so nothing is followed; a run left open, or one a link pointed at, is read.
    fn load_published(&mut self, peers: &Peers) {
        let (host, opened) = {
            let mut s = self.state.borrow_mut();
            s.runner = Load::Ready(None);
            s.runs = Load::Loading;
            s.partial = false;
            (s.host.clone(), s.open.as_ref().map(|o| o.at.clone()))
        };
        self.watch.mark_dirty();
        let p = match self.publication(peers) {
            Some(Ok(p)) => p,
            Some(Err(why)) => {
                self.state.borrow_mut().runs = Load::Failed(why);
                return;
            }
            None => return,
        };
        let (state, dirty) = (self.state.clone(), self.watch.flag());
        {
            let (state, dirty, host) = (state.clone(), dirty.clone(), host.clone());
            let (src, of) = (Source::Published(p.clone()), host.clone());
            act(
                async move { entity_sdk_repos::kept::subjects(&src, &of).await },
                move |read| {
                    let mut s = state.borrow_mut();
                    if s.host == host {
                        s.repos = read.into_iter().map(|(h, repo)| (h, repo.name)).collect();
                    }
                    dirty.mark();
                },
            );
        }
        let (asked, read_p) = (host.clone(), p.clone());
        act(
            async move { published::runs(&read_p, &asked).await },
            move |read| {
                let at = {
                    let mut s = state.borrow_mut();
                    if s.host != host {
                        return;
                    }
                    match read {
                        Ok(listed) => {
                            s.partial = !listed.complete;
                            s.runs = Load::Ready(listed.items);
                        }
                        Err(e) => s.runs = Load::of(Err(e)),
                    }
                    aimed_run(&mut s).or(opened)
                };
                if let Some(at) = at {
                    open_published(&p, &host, at, &state, &dirty);
                }
                dirty.mark();
            },
        );
    }

    /// The road every read takes: the system peer's dispatch handle, made as that peer.
    fn road(&self, peers: &Peers) -> Option<DispatchHandle> {
        peers.dispatch_handle(&self.peer_id)
    }

    /// Open the run at `at` and read the records about each of its outputs from the host.
    fn open_run(&mut self, peers: &Peers, at: String) {
        let host = self.state.borrow().host.clone();
        if let Some(p) = self.publication(peers) {
            if let Ok(p) = p {
                open_published(&p, &host, at, &self.state, &self.watch.flag());
            }
            return;
        }
        let Some(d) = self.road(peers) else { return };
        open_and_read(&d, &host, at, &self.state, &self.watch.flag());
    }

    /// Where a run's bytes are read: through the run on its host, or from the host's publication.
    /// `None`: no road to either.
    fn bytes_road(&self, peers: &Peers, host: &str) -> Option<published::Road> {
        if let Some(p) = self.publication(peers) {
            return p.ok().map(published::Road::Published);
        }
        Some(published::Road::Live { dispatch: self.road(peers)?, host: host.to_string() })
    }

    /// The open run, its row, the host and the blob of the file at `rel` in `output`.
    fn file_of(&self, output: &str, rel: &str) -> Option<(String, String, RunRow, Hash)> {
        let s = self.state.borrow();
        let (open, row) = s.open_row()?;
        let blob = open.content_of(output, rel)?;
        Some((s.host.clone(), open.at.clone(), row.clone(), blob))
    }

    /// Show the file at `rel` in `output` under its output, read through the run; asked again for
    /// the file shown, close it.
    fn show_file(&mut self, peers: &Peers, output: String, rel: String) {
        {
            let mut s = self.state.borrow_mut();
            let Some(open) = s.open.as_mut() else { return };
            if open.shown.as_ref().is_some_and(|f| f.output == output && f.rel == rel) {
                open.shown = None;
                drop(s);
                return self.watch.mark_dirty();
            }
        }
        let Some((host, at, row, blob)) = self.file_of(&output, &rel) else {
            return;
        };
        let Some(road) = self.bytes_road(peers, &host) else { return };
        if let Some(open) = self.state.borrow_mut().open.as_mut() {
            open.shown = Some(Shown { output: output.clone(), rel: rel.clone(), text: Load::Loading });
        }
        self.watch.mark_dirty();
        let (state, dirty) = (self.state.clone(), self.watch.flag());
        act(
            async move { published::run_bytes_over(&road, &row.at, &row.run, &blob).await },
            move |read| {
                let text = Load::of_bytes(read.map(Text::of));
                land(&state, &host, &at, &|o| {
                    if let Some(f) = o.shown.as_mut().filter(|f| f.output == output && f.rel == rel) {
                        f.text = text.clone();
                    }
                });
                dirty.mark();
            },
        );
    }

    /// Save the file at `rel` in `output` as a download, read through the run.
    fn save_file(&mut self, peers: &Peers, output: String, rel: String) {
        let Some((host, at, row, blob)) = self.file_of(&output, &rel) else {
            return;
        };
        let Some(road) = self.bytes_road(peers, &host) else { return };
        {
            let mut s = self.state.borrow_mut();
            let Some(open) = s.open.as_mut() else { return };
            if open.saving.is_some() {
                return; // one save at a time: a second press would read the same bytes again
            }
            open.save_failed = None;
            open.saving = Some((output.clone(), rel.clone()));
        }
        self.watch.mark_dirty();
        let name = saved_name(&output, &rel);
        let (state, dirty) = (self.state.clone(), self.watch.flag());
        act(
            async move { published::run_bytes_over(&road, &row.at, &row.run, &blob).await },
            move |read| {
                let saved = read.map_err(|e| e.to_string()).and_then(|bytes| save(&name, &bytes));
                land(&state, &host, &at, &|o| {
                    o.saving = None;
                    if let Err(why) = &saved {
                        o.save_failed = Some((output.clone(), rel.clone(), why.clone()));
                    }
                });
                dirty.mark();
            },
        );
    }
}

/// ⭐ **The run a link pointed at, from the list just read**, taken once: a kept run by the hash it is
/// kept under (a live row by its run's hash), or the newest run that made what a record attests. One
/// the list does not hold is said ([`State::aim_missed`]). Following stops: the person asked for this.
pub fn aimed_run(s: &mut State) -> Option<String> {
    let aimed = s.aimed.take()?;
    s.follow = false;
    let Load::Ready(rows) = &s.runs else {
        s.aim_missed = true;
        return None;
    };
    let at = match &aimed {
        Pointed::Run { run, .. } => rows
            .iter()
            .find(|r| r.run.to_entity().is_ok_and(|e| e.content_hash == *run))
            .map(|r| r.at.clone()),
        Pointed::Made(made) => published::runs_that_made(rows, made).first().map(|r| r.at.clone()),
    };
    s.aim_missed = at.is_none();
    at
}

/// Open the run at `at` as the list holds it, read from `host`'s publication (BLD-3): what it printed,
/// each output's files and the records about it. Where an input came from is not read there.
fn open_published(p: &Published, host: &str, at: String, state: &Rc<RefCell<State>>, dirty: &DirtyFlag) {
    let Some(row) = (match &state.borrow().runs {
        Load::Ready(rows) => rows.iter().find(|r| r.at == at).cloned(),
        _ => None,
    }) else {
        state.borrow_mut().open = Some(OpenRun::reading(&at));
        return dirty.mark();
    };
    let mut open = OpenRun::reading(&at);
    open.origins = Load::Ready(BTreeMap::new());
    for name in row.run.outputs.keys() {
        open.records.insert(name.clone(), Load::Loading);
        open.files.insert(name.clone(), Load::Loading);
    }
    if row.run.log.is_some() {
        open.log = Some(Load::Loading);
    }
    state.borrow_mut().open = Some(open);
    dirty.mark();
    let back = || (host.to_string(), at.clone(), state.clone(), dirty.clone());
    if let Some(log) = row.run.log {
        let (p, back) = (p.clone(), back());
        act(async move { published::bytes(&p, &log).await }, move |read| {
            let (host, at, state, dirty) = back;
            let text = Load::of_bytes(read.map(Text::of));
            land(&state, &host, &at, &|o| o.log = Some(text.clone()));
            dirty.mark();
        });
    }
    for (name, output) in row.run.outputs {
        let (p2, asked, back2, n) = (p.clone(), host.to_string(), back(), name.clone());
        act(async move { published::records_about(&p2, &asked, &output).await }, move |read| {
            let (host, at, state, dirty) = back2;
            let read = Load::of(read.map(|r| reviewed(&r)));
            land(&state, &host, &at, &|o| {
                o.records.insert(n.clone(), read.clone());
            });
            dirty.mark();
        });
        let (p2, back2) = (p.clone(), back());
        act(async move { published::files(&p2, &output).await }, move |read| {
            let (host, at, state, dirty) = back2;
            let read = Load::of(read);
            land(&state, &host, &at, &|o| {
                o.files.insert(name.clone(), read.clone());
            });
            dirty.mark();
        });
    }
}

/// ⭐ **Another run in the list took `made` as an input**: an intermediate output, which a publication
/// carries by its hash only (meta `-22-u` MB-22u-2), so its files not being served is that, not a fault.
pub fn taken_by_another(runs: &[RunRow], made: &Hash) -> bool {
    runs.iter().any(|row| row.run.inputs.values().any(|h| h == made))
}

/// The name a saved file takes: its own, or the output's for an output that is one file.
pub fn saved_name(output: &str, rel: &str) -> String {
    rel.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or(output).to_string()
}

#[cfg(target_arch = "wasm32")]
fn save(name: &str, bytes: &[u8]) -> Result<(), String> {
    crate::adapters::entity::ops::download::save_bytes(name, bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn save(_name: &str, _bytes: &[u8]) -> Result<(), String> {
    Err("saving a download needs a browser".into()) // i18n-ignore — native builds only; no window saves there
}

/// Put an answer into the open run, only while the same host and run are still open.
fn land(state: &Rc<RefCell<State>>, host: &str, at: &str, put: &dyn Fn(&mut OpenRun)) {
    let mut s = state.borrow_mut();
    if s.host == host {
        if let Some(open) = s.open.as_mut().filter(|o| o.at == at) {
            put(open);
        }
    }
}

/// Open the run at `at` as the list holds it, and read from `host` what each of its outputs holds and
/// the records about it, and what each of its inputs was. A run the list no longer holds stays open
/// with nothing to read: the renderer says so.
fn open_and_read(
    d: &DispatchHandle,
    host: &str,
    at: String,
    state: &Rc<RefCell<State>>,
    dirty: &DirtyFlag,
) {
    let Some(row) = (match &state.borrow().runs {
        Load::Ready(rows) => rows.iter().find(|r| r.at == at).cloned(),
        _ => None,
    }) else {
        state.borrow_mut().open = Some(OpenRun::reading(&at));
        return dirty.mark();
    };
    let mut open = OpenRun::reading(&at);
    for name in row.run.outputs.keys() {
        open.records.insert(name.clone(), Load::Loading);
        open.files.insert(name.clone(), Load::Loading);
    }
    // A run still going is not kept yet, so its whole log is read once it has ended; until then, what
    // it has printed so far, from its live log.
    let log = row.run.log.filter(|_| row.run.state == "ended");
    if log.is_some() {
        open.log = Some(Load::Loading);
    }
    let live = going(&row.run).then_some(open.opening);
    if live.is_some() {
        open.live = Some(Load::Loading);
    }
    state.borrow_mut().open = Some(open);
    dirty.mark();
    if let Some(opening) = live {
        follow(d.clone(), host.to_string(), at.clone(), opening, Rc::downgrade(state), dirty.clone(), 0, 0);
    }

    if let Some(log) = log {
        let (d2, asked, back) = (d.clone(), host.to_string(), (host.to_string(), at.clone(), state.clone(), dirty.clone()));
        let (run, run_at) = (row.run.clone(), row.at.clone());
        act(
            async move { entity_sdk_builds_handler::run_bytes(&d2, &asked, &run_at, &run, &log).await },
            move |read| {
                let (host, at, state, dirty) = back;
                let text = Load::of_bytes(read.map(Text::of));
                land(&state, &host, &at, &|o| o.log = Some(text.clone()));
                dirty.mark();
            },
        );
    }
    for (name, output) in row.run.outputs.clone() {
        let (d2, asked, back) = (d.clone(), host.to_string(), (host.to_string(), at.clone(), state.clone(), dirty.clone()));
        let n = name.clone();
        act(
            async move { client::records_about(&d2, &asked, &output).await },
            move |read| {
                let (host, at, state, dirty) = back;
                let read = Load::of(read.map(|r| reviewed(&r)));
                land(&state, &host, &at, &|o| {
                    o.records.insert(n.clone(), read.clone());
                });
                dirty.mark();
            },
        );
        let (d2, asked, back) = (d.clone(), host.to_string(), (host.to_string(), at.clone(), state.clone(), dirty.clone()));
        act(
            async move { client::held_files(&d2, &asked, &output).await },
            move |read| {
                let (host, at, state, dirty) = back;
                let read = Load::of(read);
                land(&state, &host, &at, &|o| {
                    o.files.insert(name.clone(), read.clone());
                });
                dirty.mark();
            },
        );
    }
    let (d2, asked, instance, inputs) = (d.clone(), host.to_string(), row.instance.clone(), row.run.inputs.clone());
    let back = (host.to_string(), at.clone(), state.clone(), dirty.clone());
    act(
        async move { build::built_from(&d2, &asked, &instance, &inputs, LOOK_AT).await },
        move |read| {
            let (host, at, state, dirty) = back;
            let read = Load::of_repo(read);
            land(&state, &host, &at, &|o| {
                o.origins = read.clone();
            });
            dirty.mark();
        },
    );
}

/// ⭐ **Follow the live log of the run open at `at`** (WORKLOAD §3.6): after `wait` ms, read it from
/// page `from`, add what it printed, and go on from the next page while the same opening is open. When
/// the log says *ended*, the list is read again and the run opens as it ended. Holds the window's
/// state weakly: a closed window ends it.
#[allow(clippy::too_many_arguments)]
fn follow(
    d: DispatchHandle,
    host: String,
    at: String,
    opening: u64,
    state: Weak<RefCell<State>>,
    dirty: DirtyFlag,
    from: u64,
    wait: u32,
) {
    if wait > 0 {
        return act(delay_ms(wait), move |()| follow(d, host, at, opening, state, dirty, from, 0));
    }
    let (d2, asked, run_at) = (d.clone(), host.clone(), at.clone());
    act(
        async move { client::read_live_log(&d2, &asked, &run_at, from).await },
        move |read| {
            let Some(rc) = state.upgrade() else { return };
            let still = {
                let s = rc.borrow();
                let listed_going = match &s.runs {
                    Load::Ready(rows) => rows.iter().any(|r| r.at == at && going(&r.run)),
                    _ => true,
                };
                // Once the list says it has ended, the list's re-read opens it as it ended.
                listed_going && s.host == host && s.open.as_ref().is_some_and(|o| o.at == at && o.opening == opening)
            };
            if !still {
                return;
            }
            let mut ended = false;
            let mut next = None;
            {
                let mut s = rc.borrow_mut();
                let Some(open) = s.open.as_mut() else { return };
                match read {
                    Ok(Some(r)) => {
                        let mut text = match open.live.take() {
                            Some(Load::Ready(Some(t))) => t,
                            _ => LiveText::default(),
                        };
                        text.take(&r, from);
                        next = Some(text.next);
                        ended = r.ended;
                        open.live = Some(Load::Ready(Some(text)));
                    }
                    // No live log there YET: the host opens it as the run starts, and a read can come
                    // first. Asked again while the list says the run is going (12-16 (i): one such
                    // answer used to stop the loop for good, and the window said *"once the run ends"*).
                    Ok(None) => {
                        if !matches!(open.live, Some(Load::Ready(Some(_)))) {
                            open.live = Some(Load::Ready(None));
                        }
                        next = Some(from);
                    }
                    Err(e) => open.live = Some(Load::of(Err(e))),
                }
            }
            dirty.mark();
            if ended {
                reread_list(&d, &host, &rc, &dirty);
            } else if let Some(next) = next {
                follow(d, host, at, opening, state, dirty, next, LIVE_EVERY_MS);
            }
        },
    );
}

/// ⭐ **While any run on the list is going, read the list again every [`LIST_EVERY_MS`]**, so the next
/// step of a build appears and a run's end is seen without Refresh. One loop per window: it ends when
/// no run is going, the host changes, or the window closes.
fn watch_list(d: &DispatchHandle, host: &str, state: &Rc<RefCell<State>>, dirty: &DirtyFlag) {
    {
        let mut s = state.borrow_mut();
        let any_going = matches!(&s.runs, Load::Ready(rows) if rows.iter().any(|r| going(&r.run)));
        if any_going {
            s.expect = 0;
        }
        if s.watching || !(any_going || s.expect > 0 || s.build_at.is_some()) || s.host != host {
            return;
        }
        s.expect = s.expect.saturating_sub(1);
        s.watching = true;
    }
    let (d, host, weak, dirty) = (d.clone(), host.to_string(), Rc::downgrade(state), dirty.clone());
    act(delay_ms(LIST_EVERY_MS), move |()| {
        let Some(rc) = weak.upgrade() else { return };
        rc.borrow_mut().watching = false;
        if rc.borrow().host == host {
            reread_list(&d, &host, &rc, &dirty);
        }
    });
}

/// Read the list again in place: the rows are replaced when the answer lands, never drawn as
/// loading, and the run open is left as it is unless it has ended since — then it opens as it ended.
fn reread_list(d: &DispatchHandle, host: &str, state: &Rc<RefCell<State>>, dirty: &DirtyFlag) {
    let (d2, asked) = (d.clone(), host.to_string());
    let (d, host, weak, dirty) = (d.clone(), host.to_string(), Rc::downgrade(state), dirty.clone());
    act(
        async move { client::host_runs(&d2, &asked).await },
        move |read| {
            let Some(state) = weak.upgrade() else { return };
            let Ok(rows) = read else {
                // A failed read while watching leaves what is shown, and the watch goes on; Refresh
                // says why.
                return watch_list(&d, &host, &state, &dirty);
            };
            let reopen = {
                let mut s = state.borrow_mut();
                if s.host != host {
                    return;
                }
                // Opened while going (it has a live log), and the list says it has ended.
                let reopen = s.open.as_ref().filter(|o| o.live.is_some()).and_then(|o| {
                    let ended = rows.iter().any(|r| r.at == o.at && !going(&r.run));
                    ended.then(|| o.at.clone())
                });
                // ⭐ The last run going has ended: a build's next step is applied only after the walk
                // sees this one end (`build::start` reads it every 2 s), so the list is read on for
                // [`EXPECT_READS`] more. Without it the watch stopped here, and `app` ran unseen
                // (12-16 (j), measured in the desktop: deps ended, app ran a minute, never listed).
                let had_going = matches!(&s.runs, Load::Ready(before) if before.iter().any(|r| going(&r.run)));
                if had_going && !rows.iter().any(|r| going(&r.run)) {
                    s.expect = EXPECT_READS;
                }
                s.runs = Load::Ready(rows);
                reopen
            };
            if let Some(at) = reopen {
                open_and_read(&d, &host, at, &state, &dirty);
            }
            follow_build(&d, &host, &state, &dirty);
            reread_build(&d, &host, &state, &dirty);
            watch_list(&d, &host, &state, &dirty);
            dirty.mark();
        },
    );
}

/// ⭐ **The build a press started, read again with the list** ([`started`]): kept for the line that
/// says a step is being got ready, and let go once it is no longer walking — then the list is read
/// [`EXPECT_READS`] more times, for its last run's end. A runner not offered yet is read again too: a
/// host told no probe image checks it on the first step's own image (`B-406`).
fn reread_build(d: &DispatchHandle, host: &str, state: &Rc<RefCell<State>>, dirty: &DirtyFlag) {
    let (at, runner_none) = {
        let s = state.borrow();
        (s.build_at.clone(), matches!(s.runner, Load::Ready(None)))
    };
    if runner_none {
        let (d, asked, host, weak, dirty) = (d.clone(), host.to_string(), host.to_string(), Rc::downgrade(state), dirty.clone());
        act(async move { client::offered(&d, &asked, ENV_CONTAINER).await }, move |read| {
            let Some(state) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if s.host == host {
                if let Ok(Some(o)) = read {
                    s.runner = Load::Ready(Some(o));
                    dirty.mark();
                }
            }
        });
    }
    let Some(at) = at else { return };
    let (d, asked, host, weak, dirty) = (d.clone(), host.to_string(), host.to_string(), Rc::downgrade(state), dirty.clone());
    act(
        async move { entity_sdk_builds_handler::read_started(&d, &asked, &at).await },
        move |read| {
            let Some(state) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if s.host != host {
                return;
            }
            match read {
                Ok(Some(record)) => {
                    if record.state != entity_sdk_builds_handler::State::Walking {
                        s.build_at = None;
                        s.expect = EXPECT_READS;
                    }
                    s.build = Some(record);
                }
                // Gone, or not readable: nothing to follow.
                _ => s.build_at = None,
            }
            dirty.mark();
        },
    );
}

/// ⭐ **The step a walking build is getting ready**: the first still pending, when no run is going —
/// its image fetched or built before its run exists. `None` while a run is going, or when the build
/// is not walking.
pub fn preparing(state: &State) -> Option<String> {
    let b = state.build.as_ref().filter(|b| b.state == entity_sdk_builds_handler::State::Walking)?;
    if matches!(&state.runs, Load::Ready(rows) if rows.iter().any(|r| going(&r.run))) {
        return None;
    }
    b.steps
        .iter()
        .find(|s| s.state == entity_sdk_builds_handler::StepState::Pending)
        .map(|s| s.step.clone())
}

/// ⭐ **While the window follows the build, open the newest run going** when nothing is open, or when
/// the run open has ended and a later one is going (the next step). A run that failed with nothing
/// after it stays open, its log shown.
fn follow_build(d: &DispatchHandle, host: &str, state: &Rc<RefCell<State>>, dirty: &DirtyFlag) {
    let next = {
        let s = state.borrow();
        let Load::Ready(rows) = &s.runs else { return };
        if !s.follow || s.host != host {
            return;
        }
        // ⭐ The build this window follows names its running step's run: that one first, whatever else
        // reads as going (`B-406`: a stale `starting` no-op held the window for a whole build).
        let named = named_run(s.build.as_ref(), rows);
        let Some(newest) = named.or_else(|| newest_going(rows)) else { return };
        let open_going = s.open.as_ref().is_some_and(|o| rows.iter().any(|r| r.at == o.at && going(&r.run)));
        let same = s.open.as_ref().is_some_and(|o| o.at == newest.at);
        let switch = if named.is_some() { !same } else { !open_going && !same };
        switch.then(|| newest.at.clone())
    };
    if let Some(at) = next {
        open_and_read(d, host, at, state, dirty);
    }
}

/// The run a walking build's record names for its running step, while the list holds it going.
pub fn named_run<'a>(build: Option<&entity_sdk_builds_handler::Started>, rows: &'a [RunRow]) -> Option<&'a RunRow> {
    let b = build.filter(|b| b.state == entity_sdk_builds_handler::State::Walking)?;
    let at = b
        .steps
        .iter()
        .find(|st| st.state == entity_sdk_builds_handler::StepState::Running)?
        .run
        .as_deref()?;
    rows.iter().find(|r| r.at == at && going(&r.run))
}

/// The host's repositories as `(id, name)`, from its catalog.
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

    /// Every element is drawn from the state through the `ctx` atoms, no closure captures one, and the
    /// run and file rows carry `data-key`, so a row arriving above another keeps each button on its own.
    fn redraws_in_place(&self) -> bool {
        true
    }

    /// A press of **Build** on this window's host: read the list until its first run appears, and
    /// follow the build. Cheap: one thread-local read a frame.
    fn tick(&mut self, peers: &Peers) {
        self.follow_grants(peers);
        if self.state.borrow().origin.is_some() {
            return; // read from a publication: nothing on it is going
        }
        let (n, on, at) = last_started();
        if n != self.seen_started {
            self.seen_started = n;
            if on == self.state.borrow().host {
                {
                    let mut s = self.state.borrow_mut();
                    s.build_at = Some(at);
                    s.follow = true;
                }
                if let Some(d) = self.road(peers) {
                    let (state, dirty) = (self.state.clone(), self.watch.flag());
                    reread_build(&d, &on, &state, &dirty);
                    watch_list(&d, &on, &state, &dirty);
                }
            }
        }
        let (n, host) = last_press();
        if n == self.seen_press {
            return;
        }
        self.seen_press = n;
        if host != self.state.borrow().host {
            return;
        }
        {
            let mut s = self.state.borrow_mut();
            s.follow = true;
            s.expect = EXPECT_READS;
        }
        let Some(d) = self.road(peers) else { return };
        let (state, dirty) = (self.state.clone(), self.watch.flag());
        watch_list(&d, &host, &state, &dirty);
    }

    /// ⭐ **Aimed at a builder's builds** (`entity+ref://{builder}/app/builds/…`, the viewer row
    /// `open_target` routes here): that builder, live when this page reaches it and from its
    /// publication otherwise; a payload naming a kept run, or a record about an output, opens that run.
    fn aim(&mut self, target: &crate::base::entity_ref::EntityRef, peers: &Peers) -> crate::shell::windowing::window::Aim {
        use crate::shell::windowing::window::Aim;
        let Some(payload) = crate::domain::open_target::payload(target, crate::domain::open_target::BUILDS_SEGMENT) else {
            return Aim::NotMine;
        };
        if target.peer().is_empty() {
            return Aim::Unusable("names no builder, and builds are somebody's"); // i18n-ignore — a D13 field
        }
        self.picked = true;
        let same = self.state.borrow().host == target.peer();
        if !same {
            self.pick(peers, target.peer());
        }
        {
            let mut s = self.state.borrow_mut();
            s.aimed = published::pointed(payload);
            s.aim_missed = false;
            s.follow = s.aimed.is_none();
        }
        // The list `pick` asked for opens what was aimed at when it lands; on the same host, read again.
        if same {
            self.load(peers);
        }
        Aim::Aimed
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { window_id, event, value } = action else {
            return;
        };
        if *window_id != self.window_id {
            return;
        }
        match event.as_str() {
            HOST_EVENT => {
                self.picked = true;
                self.seen_grant = crate::adapters::connectivity::grant_follower::held_token(peers, &self.peer_id, value);
                self.pick(peers, value)
            }
            RUN_EVENT if value.is_empty() => {
                let mut s = self.state.borrow_mut();
                s.open = None;
                s.follow = false;
                self.watch.mark_dirty();
            }
            RUN_EVENT => {
                self.state.borrow_mut().follow = false;
                self.open_run(peers, value.clone())
            }
            REFRESH_EVENT => {
                self.state.borrow_mut().follow = true;
                self.load(peers)
            }
            DETAILS_EVENT => {
                let mut s = self.state.borrow_mut();
                s.details_open = !s.details_open;
                self.watch.mark_dirty();
            }
            SHOW_FILE_EVENT => {
                if let Some((output, rel)) = parse_file_value(value) {
                    self.show_file(peers, output, rel);
                }
            }
            SAVE_FILE_EVENT => {
                if let Some((output, rel)) = parse_file_value(value) {
                    self.save_file(peers, output, rel);
                }
            }
            MORE_FILES_EVENT => {
                if let Some(open) = self.state.borrow_mut().open.as_mut() {
                    open.pages.more(value);
                }
                self.watch.mark_dirty();
            }
            MORE_RUNS_EVENT => {
                self.state.borrow_mut().pages.more(RUNS_LIST);
                self.watch.mark_dirty();
            }
            _ => {}
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        // The peer this origin serves leads the picker (`B-450`), as it leads Repositories'.
        let here = crate::shell::views::repos::served_here(peers, &self.peer_id);
        let hosts = crate::shell::views::repos::ordered(hosts(peers, &self.peer_id), &Default::default(), here.as_deref());
        let name = |pid: &str| crate::shell::views::display_name(peers, pid);
        crate::shell::dom::builds::render(container, ctx, &self.state.borrow(), &hosts, &name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;
    use entity_sdk_workload::records::{Isolation, Resources, Run};
    use entity_hash::Hash;

    /// The first native peer is where a new window opens, never a host read from its publication.
    #[test]
    fn a_window_opens_on_the_native_peer() {
        let hosts = vec![
            ("me".to_string(), Whose::ThisDevice),
            ("P".into(), Whose::Published),
            ("B".into(), Whose::NativePeer),
            ("C".into(), Whose::Connected),
        ];
        assert_eq!(first_host(&hosts, "me", Some("P")), "B", "a native peer first, even over the peer served here");
        assert_eq!(first_host(&hosts[..1], "me", None), "me", "no native peer: this device");
        // ⭐ `B-450`: a visitor manages no computer; the window opens on the peer this origin serves.
        assert_eq!(first_host(&[hosts[0].clone(), hosts[1].clone()], "me", Some("P")), "P");
        assert_eq!(first_host(&hosts[..1], "me", Some("P")), "me", "a peer served here that is not a host is not opened");
    }

    /// ⭐ `B-450`: a host read from its publication is read from where the deployment serves it, from
    /// the first read — a window that opened on it live sat on *Loading…*; this device is read live.
    #[test]
    fn a_published_host_is_read_from_its_origin_and_this_device_live() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let publisher = "2KGMVrFZSACajPoRt2KxKnhH4CsaFqZWSUm8B8wEipKaPh";
        crate::domain::content_site::origins::seed_deployment_origin(&peers, &sys, publisher, "https://entitychurch.org/");
        assert_eq!(origin_of(&peers, &sys, publisher).as_deref(), Some("https://entitychurch.org"));
        assert_eq!(origin_of(&peers, &sys, &sys), None);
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

    /// A repository the host does not let this peer read is a refusal there too, never *not a
    /// repository's build* and never a failure.
    #[test]
    fn a_refused_repository_read_is_a_refusal() {
        type Origins = BTreeMap<String, BuiltFrom>;
        let refused: Load<Origins> = Load::of_repo(Err(RepoActError::Refused { op: "get", status: 403 }));
        assert_eq!(refused, Load::Refused);
        let other: Load<Origins> = Load::of_repo(Err(RepoActError::Refused { op: "get", status: 500 }));
        assert!(matches!(other, Load::Failed(_)));
        let none = Origins::from([("src".to_string(), BuiltFrom::NotARepository)]);
        assert_eq!(Load::of_repo(Ok(none.clone())), Load::Ready(none));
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

    /// A file's buttons name its output and its path, the path `""` for an output that is one file,
    /// and a saved file takes its own name.
    #[test]
    fn a_files_value_names_its_output_and_path() {
        assert_eq!(parse_file_value(&file_value("out", "bin/tool")), Some(("out".into(), "bin/tool".into())));
        assert_eq!(parse_file_value(&file_value("log", "")), Some(("log".into(), String::new())));
        assert_eq!(saved_name("out", "bin/tool"), "tool");
        assert_eq!(saved_name("hello", ""), "hello", "one file: the output's name");
    }

    /// Bytes that are not text are said as how many, never shown as mojibake.
    #[test]
    fn bytes_that_are_not_text_are_counted() {
        assert_eq!(Text::of(b"ok\n".to_vec()), Text::Text("ok\n".into()));
        assert_eq!(Text::of(vec![0xff, 0xfe, 0x00]), Text::NotText(3));
    }

    /// A refusal of the bytes is a refusal, as every other read's is (S5).
    #[test]
    fn a_refused_byte_read_is_a_refusal() {
        let refused: Load<Text> = Load::of_bytes(Err(ClosureMiss::Refused { status: 403, detail: String::new() }));
        assert_eq!(refused, Load::Refused);
        assert!(matches!(Load::<Text>::of_bytes(Err(ClosureMiss::NotServed)), Load::Failed(_)));
    }

    /// A run is named by its repository and step: the longest repository id it begins with, so a
    /// repository whose id holds `-` is not cut short, and an instance no repository makes is `None`.
    #[test]
    fn a_runs_instance_reads_as_its_repository_and_step() {
        let repos = vec![
            ("entity-browser-rust".to_string(), "entity-browser-rust".to_string()),
            ("entity".to_string(), "Entity".to_string()),
            ("tool".to_string(), "Tool".to_string()),
        ];
        assert_eq!(step_of("entity-browser-rust-deps", &repos), Some(("entity-browser-rust", Some("deps".into()))));
        assert_eq!(step_of("entity-browser-rust", &repos), Some(("entity-browser-rust", None)));
        assert_eq!(step_of("tool", &repos), Some(("Tool", None)), "a build of one step: the repository's name");
        assert_eq!(step_of("entity-x", &repos), Some(("Entity", Some("x".into()))));
        assert_eq!(step_of("tool-", &repos), None, "no step after the `-`");
        assert_eq!(step_of("greeting", &repos), None, "not a repository's build: named by its instance");
        assert_eq!(step_of("entity-browser-rust-deps", &[]), None, "catalog unread");
        // Grouped (BUILD-FILE §15.1, WORKLOAD 23.1): `{H}/{step}`, and a build file of one's `build` unsaid.
        assert_eq!(step_of("entity-browser-rust/deps", &repos), Some(("entity-browser-rust", Some("deps".into()))));
        assert_eq!(step_of("tool/build", &repos), Some(("Tool", None)), "a build of one step: the repository's name");
        assert_eq!(step_of("greeting/build", &repos), None, "a group no repository is");
    }

    /// An output another run took is the publication's digest-only kind; one nobody took is final.
    #[test]
    fn an_output_another_run_takes_is_an_intermediate() {
        let (deps, app) = (Hash::compute("test", b"deps out"), Hash::compute("test", b"app out"));
        let mut fetch = run_row("fetch", "ended", 1);
        fetch.run.outputs.insert("out".into(), deps);
        let mut build = run_row("app", "ended", 2);
        build.run.inputs.insert("deps".into(), deps);
        build.run.outputs.insert("out".into(), app);
        let runs = vec![fetch, build];
        assert!(taken_by_another(&runs, &deps), "`deps`' output is `app`'s input");
        assert!(!taken_by_another(&runs, &app), "the AppImage is the final output");
    }

    fn run_row(at: &str, state: &str, started_at: u64) -> RunRow {
        use entity_sdk_workload::records::{Isolation, Resources, Run};
        let run = Run {
            id: at.into(),
            description: Hash::compute("test", b"d"),
            idempotency_key: String::new(),
            attempt: 1,
            lifecycle: String::new(),
            runner: BTreeMap::new(),
            system: String::new(),
            sandbox: false,
            hermetic: false,
            isolation: Isolation { network: true, files: true, privilege: true },
            instance: "fresh".into(),
            presented: 1,
            inputs: BTreeMap::new(),
            limit_ms: None,
            given: Resources::default(),
            started_at,
            state: state.into(),
            ended_at: None,
            exit_code: None,
            ended_by: None,
            limit: None,
            outputs: BTreeMap::new(),
            log: None,
            reason: None,
        };
        RunRow { at: at.into(), instance: "i".into(), run }
    }

    /// The run followed is the newest still going; none when nothing is going.
    #[test]
    fn the_run_followed_is_the_newest_going() {
        let rows = vec![run_row("a", "ended", 30), run_row("b", "running", 10), run_row("c", "starting", 20)];
        assert_eq!(newest_going(&rows).map(|r| r.at.as_str()), Some("c"));
        assert!(newest_going(&rows[..1]).is_none());
    }

    /// ⭐ `B-406`: a walking build whose next step has no run yet is *being got ready* (its image fetched
    /// or built first, minutes on a cold machine), and the window says which step; not while a run is
    /// going, and not once the build has ended. Falsify: `preparing` ignoring the runs ⇒ the second
    /// assertion reads `Some`, RED; ignoring the record's state ⇒ the third, RED.
    #[test]
    fn a_walking_build_with_no_run_going_is_getting_its_next_step_ready() {
        use entity_sdk_builds_handler::{Started, State as Walk, Step, StepState};
        let step = |name: &str, state| Step { step: name.into(), state, run: None, why: None };
        let record = |state| Started {
            id: "b".into(),
            repository: "r".into(),
            subject: "h".into(),
            version: Hash::compute("test", b"v"),
            key: "k".into(),
            by: "p".into(),
            started_at: 1,
            state,
            why: None,
            steps: vec![step("deps", StepState::Ran), step("app", StepState::Pending)],
            asked: None,
            plans: Default::default(),
            plan_runs: Default::default(),
        };
        let mut s = State {
            runner: Load::Ready(None),
            runs: Load::Ready(vec![run_row("a", "ended", 1)]),
            build_at: Some("at".into()),
            build: Some(record(Walk::Walking)),
            ..State::on("B".into())
        };
        assert_eq!(preparing(&s).as_deref(), Some("app"));
        s.runs = Load::Ready(vec![run_row("a", "running", 1)]);
        assert_eq!(preparing(&s), None, "a run is going: it shows itself");
        s.runs = Load::Ready(vec![run_row("a", "ended", 1)]);
        s.build = Some(record(Walk::Ended));
        assert_eq!(preparing(&s), None, "the build has ended");
    }

    /// ⭐ BLD-3: a link opens the run it points at, taken once. At a record (`provenance/{P}/…`): the
    /// newest run that made P, never another output's. At a kept run: that run, by the hash it is kept
    /// under. Pointing at nothing listed is said, and following stops either way. Falsify:
    /// `runs_that_made` matching any output ⇒ `x` opens, RED.
    #[test]
    fn a_link_opens_the_run_it_points_at_or_says_it_is_not_there() {
        let (p, other) = (Hash::compute("test", b"P"), Hash::compute("test", b"other"));
        let made = |at: &str, n: u64, out: Hash| {
            let mut r = run_row(at, "ended", n);
            r.run.outputs.insert("out".into(), out);
            r
        };
        // Newest first, as both reads list them.
        let rows = vec![made("x", 4, other), made("new", 3, p), made("old", 2, p)];
        let mut s = State { runs: Load::Ready(rows.clone()), ..State::on("B".into()) };
        s.aimed = Some(Pointed::Made(p));
        assert_eq!(aimed_run(&mut s).as_deref(), Some("new"));
        assert!(s.aimed.is_none() && !s.follow && !s.aim_missed);
        assert_eq!(aimed_run(&mut s), None, "taken once");

        let kept = rows[2].run.to_entity().unwrap().content_hash;
        s.aimed = Some(Pointed::Run { group: Some("H".into()), run: kept });
        assert_eq!(aimed_run(&mut s).as_deref(), Some("old"));

        s.aimed = Some(Pointed::Made(Hash::compute("test", b"nobody made this")));
        assert_eq!(aimed_run(&mut s), None);
        assert!(s.aim_missed, "said, never an empty window");
    }

    /// ⭐ `B-406`: the run a walking build names for its running step is the one followed, even when an
    /// older run still reads as going. Falsify: `named_run` ignoring the record ⇒ `None`, RED.
    #[test]
    fn the_run_followed_is_the_one_the_build_names() {
        use entity_sdk_builds_handler::{Started, State as Walk, Step, StepState};
        let rows = vec![run_row("app", "running", 20), run_row("probe", "starting", 10)];
        let b = |state| Started {
            id: "b".into(),
            repository: "r".into(),
            subject: "h".into(),
            version: Hash::compute("test", b"v"),
            key: "k".into(),
            by: "p".into(),
            started_at: 1,
            state,
            why: None,
            steps: vec![Step { step: "app".into(), state: StepState::Running, run: Some("app".into()), why: None }],
            asked: None,
            plans: Default::default(),
            plan_runs: Default::default(),
        };
        assert_eq!(named_run(Some(&b(Walk::Walking)), &rows).map(|r| r.at.as_str()), Some("app"));
        assert!(named_run(Some(&b(Walk::Ended)), &rows).is_none());
        assert!(named_run(None, &rows).is_none());
    }

    /// A build a press started is recorded with its host and its record's path.
    #[test]
    fn a_started_build_is_counted_with_its_host_and_record() {
        let (before, _, _) = last_started();
        started("B", "/B/app/builds/started/x");
        assert_eq!(last_started(), (before + 1, "B".to_string(), "/B/app/builds/started/x".to_string()));
    }

    /// A press of **Build** is seen once by the window that has not answered it.
    #[test]
    fn a_press_is_counted_with_its_host() {
        let (before, _) = last_press();
        pressed("B");
        assert_eq!(last_press(), (before + 1, "B".to_string()));
    }

    #[test]
    fn window_type_is_system_scoped() {
        assert_eq!(BuildsWindow::window_type().scope, crate::shell::windowing::window::WindowScope::System);
    }

    // -----------------------------------------------------------------------
    // ⭐ **BLD-3's gate: a builder's published builds read back with no peer at all** (`B-407` BR-18d-4).
    //
    // A run kept under its repository's `{H}`, its output (a directory, one file of more than one chunk)
    // and its log, and the `build-provenance` record about that output, are projected into a real signed
    // root the way every publish axis writes (`publish_writer::write_entity` into the one
    // `RootProjector`, the closure by hash, then `finish`). Then the output directory is read as a
    // static origin through `entity_sdk_builds_handler::published`, the reads the Builds window makes:
    // the run list, the output's files, a file's bytes, the log, the records about the output. And the
    // link a release prints (`entity+ref://{builder}/app/builds/provenance/{P}/{a}`) routes to the Builds
    // window and opens that run.
    //
    // ⚠ **What this does not hold**: which of a builder's builds `publish` chooses to write. That is the
    // `builds` axis (BLD-2's publish half), which writes these same keys; this gate holds the reading of
    // them.
    // -----------------------------------------------------------------------

    const ORIGIN: &str = "https://builds.example";
    const SEED: [u8; 32] = *b"a-builder-that-published-a-run01";

    /// A published directory as an origin: `{origin}/{rel}` is `{dir}/{rel}`, absent is 404.
    struct DirBin(PathBuf);

    impl entity_sdk_port::fetch::BinSource for DirBin {
        fn get(
            &self,
            url: String,
            _: entity_sdk_port::fetch::Freshness,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, entity_sdk_port::fetch::PollError>>>> {
            let path = self.0.join(url.trim_start_matches(ORIGIN).trim_start_matches('/'));
            Box::pin(async move { std::fs::read(&path).map_err(|_| entity_sdk_port::fetch::PollError::NotFound(404)) })
        }
    }

    fn run_of(outputs: BTreeMap<String, Hash>, log: Hash) -> Run {
        Run {
            id: "r1".into(),
            description: Hash::compute("test", b"the step's description"),
            idempotency_key: "k".into(),
            attempt: 1,
            lifecycle: "job".into(),
            runner: BTreeMap::new(),
            system: "x86_64-linux".into(),
            sandbox: true,
            hermetic: false,
            isolation: Isolation { network: true, files: true, privilege: false },
            instance: "fresh".into(),
            presented: 1,
            inputs: BTreeMap::from([("src".to_string(), Hash::compute("test", b"the version's bundle"))]),
            limit_ms: None,
            given: Resources::default(),
            started_at: 1_000,
            state: "ended".into(),
            ended_at: Some(2_000),
            exit_code: Some(0),
            ended_by: None,
            limit: None,
            outputs,
            log: Some(log),
            reason: None,
        }
    }

    /// Red, measured, with the builds row dropped from `open_target::viewers` (the link routes nowhere).
    #[test]
    fn a_builders_published_builds_read_back_with_no_peer_and_a_release_link_opens_its_run() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        let kp = entity_crypto::Keypair::from_seed(SEED);
        let peer = kp.peer_id().to_string();

        // The output: `bin/hello`, of more than one chunk, and what the run printed.
        let store: Arc<dyn entity_store::ContentStore> = Arc::new(entity_store::MemoryContentStore::new());
        let hello: Vec<u8> = (0..1_300_000u32).map(|i| (i % 251) as u8).collect();
        let (hello_at, mut by_hash) = crate::domain::apps::assets::stage_bytes(&hello, &store).unwrap();
        let (log_at, log_closure) = crate::domain::apps::assets::stage_bytes(b"step ran\n", &store).unwrap();
        by_hash.extend(log_closure);
        let entries = BTreeMap::from([("bin/hello".to_string(), BundleEntry::File { content: hello_at.blob, executable: true })]);
        let (name, nodes) = entity_sdk_workload::bundle::name_of(&entries).unwrap();
        by_hash.extend(nodes);
        by_hash.extend(entries.values().map(|e| entity_sdk_workload::bundle::entry_entity(e).unwrap()));

        let run = run_of(BTreeMap::from([("out".to_string(), name)]), log_at.blob).to_entity().unwrap();
        let h = "00aa11bb";
        let run_key = format!("{}{h}/runs/{}", published::BUILDS_KEY, run.content_hash.to_hex());
        let record = entity_attestation::AttestationData {
            attesting: Hash::compute("test", peer.as_bytes()),
            attested: name,
            properties: Vec::new(),
            supersedes: None,
            not_before: None,
            expires_at: None,
        }
        .to_entity()
        .unwrap();
        let record_key = format!("{}provenance/{}/{}", published::BUILDS_KEY, name.to_hex(), record.content_hash.to_hex());
        {
            // Through the publish's own `builds` axis, as `publish --builds=` projects it.
            use crate::domain::content_site::{paths, signed_root::RootProjector};
            use crate::domain::publish_axes::{BuildsAxis, PublishAxis};
            let planned = entity_sdk_builds_handler::publish::Publication {
                keyed: BTreeMap::from([(run_key.clone(), run.clone()), (record_key.clone(), record.clone())]),
                by_hash: by_hash.clone(),
                groups: vec![entity_sdk_builds_handler::publish::Group { h: h.into(), runs: 1, outputs: 1, digest_only: 0, records: 1 }],
            };
            let mut root = RootProjector::new(kp).unwrap().with_published_at(Some(3_000));
            BuildsAxis { publication: Some(&planned) }.project(&out, &peer, "", &mut root).expect("the axis projects");
            root.finish(&paths::prefixed_root(&out, "")).expect("the root signs");
        }

        let bin = Rc::new(DirBin(out.clone()));
        crate::domain::feed::feed_read::block_on(async {
            let p = Published::new(ORIGIN, &peer, bin.clone()).unwrap();
            let listed = published::runs(&p, &peer).await.expect("the runs read from the origin");
            assert!(listed.complete, "a walk of one run finishes");
            assert_eq!(listed.items.len(), 1, "the run, and not its record, is a run");
            let row = &listed.items[0];
            assert_eq!((row.instance.as_str(), row.at.as_str()), (h, format!("/{peer}/{run_key}").as_str()));
            assert_eq!(row.run.outputs["out"], name);

            assert_eq!(published::files(&p, &name).await.unwrap(), Some(entries.clone()), "the output's files, by its name");
            assert_eq!(published::bytes(&p, &hello_at.blob).await.unwrap(), hello, "a file of more than one chunk");
            assert_eq!(published::bytes(&p, &log_at.blob).await.unwrap(), b"step ran\n");
            let records = published::records_about(&p, &peer, &name).await.unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].statement.attested, name);
            assert_eq!(records[0].at, format!("/{peer}/{record_key}"));

            // An output the origin does not hold is none, and a name the read entries do not compute is
            // refused: the file entry's own hash names a one-file bundle, never the directory.
            assert_eq!(published::files(&p, &Hash::compute("test", b"never built")).await.unwrap(), None);
            let file_entry = entity_sdk_workload::bundle::entry_entity(&entries["bin/hello"]).unwrap().content_hash;
            let one = published::files(&p, &file_entry).await.unwrap().unwrap();
            assert_ne!(one, entries, "the entry alone reads as a one-file bundle");

            // ⭐ The link a release prints: routed to the Builds window, it opens the run that made P.
            let link = format!("entity+ref://{peer}/{record_key}");
            let target = crate::domain::open_target::parse(&link).expect("the link parses");
            assert_eq!(
                crate::domain::open_target::route(&target),
                crate::domain::open_target::Routing::Viewer(crate::domain::open_target::BUILDS)
            );
            let payload = crate::domain::open_target::payload(&target, crate::domain::open_target::BUILDS_SEGMENT).unwrap();
            assert_eq!(published::pointed(payload), Some(Pointed::Made(name)));
            let mut s = State {
                runs: Load::Ready(listed.items.clone()),
                aimed: published::pointed(payload),
                ..State::on(peer.clone())
            };
            assert_eq!(aimed_run(&mut s), Some(row.at.clone()));
        });
    }

    /// ⭐ meta `-21-m` BR-21m-2 and BR-21m-1: the two links the front door prints, as a browser hands them
    /// over (percent-encoded). A repository's reaches the Repositories window, its payload the id
    /// `repos::aim` opens; a release's build reaches this window, its payload the output a record attests.
    /// Falsify: drop the builds row from `open_target::viewers` ⇒ *"no window shows that address"*, RED.
    #[test]
    fn a_link_to_a_repository_or_to_a_releases_build_reaches_its_window() {
        use crate::domain::open_link::{one, read, OpenLink};
        use crate::domain::open_target::{payload, BUILDS_SEGMENT, REPOS_SEGMENT};
        let got = read("?open=entity%2Bref%3A%2F%2F2KPub%2Fapp%2Frepos%2Fentity-browser-rust", "2KMe");
        let OpenLink::Window { window_type, target } = &got[0] else { panic!("{got:?}") };
        assert_eq!(*window_type, crate::shell::views::repos::TYPE_NAME);
        assert_eq!(target.peer(), "2KPub");
        let id = payload(target, REPOS_SEGMENT).unwrap().split('/').next().unwrap();
        assert!(entity_sdk_repos::records::RepoId::parse(id).is_ok(), "the id the window opens");

        let (p, a) = (Hash::compute("test", b"the AppImage"), Hash::compute("test", b"its record"));
        let link = format!("entity+ref://2KPub/app/builds/provenance/{}/{}", p.to_hex(), a.to_hex());
        let OpenLink::Window { window_type, target } = one(&link, "2KMe") else { panic!("{link}") };
        assert_eq!(window_type, TYPE_NAME);
        assert_eq!(published::pointed(payload(&target, BUILDS_SEGMENT).unwrap()), Some(Pointed::Made(p)));
    }
}
