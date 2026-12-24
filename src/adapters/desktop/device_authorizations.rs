//! **A device that connected and can see nothing is VISIBLE — wherever you are**
//! (`B-107` step 3).
//!
//! ⭐ **2026-11-30 (e): there is no *authorize* any more** (`REFERENCE-CONNECTIONS-UI`
//! §5). Its grant and folder Share wrote one policy entry and erased each other,
//! so what a connected device can see is what you SHARE with it. *Pending* below
//! now means *connected, and nothing shared with it*. The banner says that, and
//! the history that follows is why the banner exists at all.
//!
//! ## The measurement this answers
//!
//! `B-107` inverted the desktop's default on 2026-11-10: the backend peer
//! ENFORCES capabilities, so a device that connects and holds no grant is
//! refused. The cost, measured the same day: **a refused peer was invisible.**
//!
//! - The cold boot opens *Apps / Entity Native Apps / Apps*. **System Overview
//!   is not in the set.**
//! - The Authorizations card was the only surface that read the pending list…
//! - …and the re-read it is built on was fired **from that window's own
//!   `render_dom`** (`due_for_auth_refresh`, called from System Overview's
//!   render and nowhere else).
//!
//! ⇒ with enforcement on, a device connects, is refused, and **the person is
//! never told.** That is the *"the authorize step isn't discoverable"* half of
//! the 2026-07-14 deferral, still true and now measured rather than asserted.
//!
//! ## Two halves, and the second one is the one that was missing
//!
//! 1. **The read runs app-wide.** [`PendingDevices::due`] owns the cadence, and
//!    the app's update pass calls it every frame — so the question *is anybody
//!    waiting* is asked whatever window happens to be open. ⛔ **The decision is
//!    deliberately NOT in a render any more**: a surface that drives the poll it
//!    reads from is only correct while somebody is looking at it, which is the
//!    definition of the defect above.
//! 2. **The answer reaches a person who is not looking for it.** A banner at the
//!    top of the layout, the same mechanism the storage warning uses — present
//!    while somebody is waiting, **gone when nobody is**, which is why it is not
//!    `inject_banner_with_id` (that one only ever adds).
//!
//! ## ⛔ D27 — this holds its own subscription, and that is not optional
//!
//! The count is a **synchronous read of shared state**, which is a read of a
//! *subscription*: on the Worker arm a `get_entity` only answers from the cache
//! mirror of a **subscribed** prefix. System Overview subscribes the
//! backend-auth prefix — so a banner that relied on that would work exactly
//! when the window a person has not opened is open. `ShareSync`'s shape is the
//! precedent: an app-lifetime [`WindowWatch`](crate::adapters::entity::window_watch::WindowWatch)
//! held here, so the prefix is subscribed from boot.
//!
//! ## Whose Requests — the entry (`B-376`, 12-13 (e))
//!
//! ⛔ **Not *am I inside Tauri*, and not *which peer does the desktop say is
//! its backend*.** Both were here until 12-13 (e), so a browser paired with B,
//! holding the same grant over the same kind of connection, never saw a
//! Request. Administering a peer is a caller holding grants (arch `AD-19`): the
//! Requests are shown for **every peer whose grant ledger the system peer can
//! read** ([`managed_peers`]), and that is learned by reading it — every peer the
//! system peer is connected to is asked ([`connected_remotes`]), an admitted read
//! puts it in the mirror, a refusal (401/403) takes it out.
//!
//! ## What this is not
//!
//! It is **not** a grant (that is folder Share's) and not a second record of who is pending — it reads the one mirror
//! `backend_auth` writes. And it is not the desktop's first run: a person still
//! has to know what the decision means, which is `B-109`'s wizard.

use crate::adapters::entity::peers::Peers;

/// How often to ask, while somebody is waiting. The operator is working the
/// authorize flow, so stay responsive.
const REFRESH_MS_ACTIVE: f64 = 1_500.0;
/// …and when nobody is. A newly connecting device appears within this interval
/// and then the fast cadence takes over.
const REFRESH_MS_IDLE: f64 = 8_000.0;
/// How often to ask again a connected peer that refused the read. A grant can
/// be conferred at any time and nobody tells us, so it is asked again — and at
/// once whenever it reconnects. ⚠ **Rarely, because a refusal is a line in that
/// peer's own access log** (B's inbound ring records every 403 with its caller):
/// at a minute, every paired browser wrote 60 *denied* rows an hour into the
/// desktop's log for asking a question whose answer had not changed.
const REFRESH_MS_REFUSED: f64 = 600_000.0;
/// ⭐ **How often a managed peer whose ledger is FOLLOWED is read anyway** ([`LedgerBells`]): only
/// the net under a subscription gone silent with nothing said (T21). Measured 12-17 on an idle
/// desktop before this: four signed reads of B every 7.5 s — 165 KB a minute to say *nothing changed*
/// (operator: *"it should generally be quiet if it's not changing"*).
const REFRESH_MS_FOLLOWED: f64 = 300_000.0;
/// A ledger subscription that failed is asked again after this long, not every frame.
#[cfg(target_arch = "wasm32")]
const LEDGER_RETRY_MS: f64 = 30_000.0;

/// ⭐ **What a managed peer's ledger read covers, as subscribe patterns**: who is connected (its
/// liveness records), who ever connected (sessions), what it gives (policy), its settings record and
/// who it says holds full access. A change under any of them is what the read would find, so a
/// notification on one makes the read due at once; nothing changing means nothing sent.
pub fn ledger_patterns(pid: &str) -> Vec<String> {
    use crate::adapters::desktop::peer_auth::{SESSION_PREFIX, STATUS_PREFIX};
    vec![
        format!("/{pid}/{STATUS_PREFIX}*"),
        format!("/{pid}/{SESSION_PREFIX}*"),
        format!("/{pid}/system/capability/policy/*"),
        entity_browser_host_settings::record_path(pid),
        format!("{}*", entity_browser_host_settings::access::full_access_prefix(pid)),
    ]
}

/// One managed peer's ledger subscriptions: being asked, all held, or failed at a time.
#[cfg(target_arch = "wasm32")] // followed from the page's frame loop
enum Bell {
    Asking,
    /// Held for the subscriptions, never read: dropping them unsubscribes.
    Held { _subscriptions: Vec<entity_sdk_port::port::Held> },
    Failed(f64),
}

/// ⭐ **B's ledger, followed rather than sampled** (operator 12-17: *"put it in the tree, subscribe,
/// when it changes it updates"*). Per managed peer, one subscription per [`ledger_patterns`]; a
/// notification marks the peer rung, and [`reads_due`] reads a rung peer at once. A peer whose
/// subscriptions are all held drops to [`REFRESH_MS_FOLLOWED`]; one that cannot be followed (the
/// Worker arm has no remote subscribe; a peer that refuses it) stays on the timers, said rather
/// than hidden.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct LedgerBells {
    /// Peers whose ledger changed: written by the ring, which is `Send + Sync`, drained by `due`.
    rung: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    bells: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, Bell>>>,
}

#[cfg(target_arch = "wasm32")]
impl LedgerBells {
    /// Follow every peer in `managed` (and drop the ones no longer there); returns `(followed,
    /// rung)`: the peers whose subscriptions are all held, and the ones that rang since last asked.
    fn tick(&self, peers: &Peers, system_pid: &str, managed: &[String], now_ms: f64) -> (Vec<String>, Vec<String>) {
        self.bells.borrow_mut().retain(|pid, _| managed.contains(pid));
        for pid in managed {
            let ask = match self.bells.borrow().get(pid) {
                None => true,
                Some(Bell::Failed(at)) => now_ms - at >= LEDGER_RETRY_MS,
                Some(_) => false,
            };
            if ask {
                self.subscribe(peers, system_pid, pid, now_ms);
            }
        }
        let followed = self
            .bells
            .borrow()
            .iter()
            .filter(|(_, b)| matches!(b, Bell::Held { .. }))
            .map(|(p, _)| p.clone())
            .collect();
        let rung = std::mem::take(&mut *self.rung.lock().unwrap_or_else(|p| p.into_inner())).into_iter().collect();
        (followed, rung)
    }

    fn subscribe(&self, peers: &Peers, system_pid: &str, pid: &str, now_ms: f64) {
        let me = peers.folder_peer(system_pid);
        let mut asking = Vec::new();
        for pattern in ledger_patterns(pid) {
            let (rung, who) = (self.rung.clone(), pid.to_string());
            let ring = Box::new(move |_path: Option<String>| {
                rung.lock().unwrap_or_else(|p| p.into_inner()).insert(who.clone());
            });
            // `open_only`: following never dials; a peer not connected is read on its timer.
            match entity_sdk_port::port::HostPeer::subscribe_remote(&me, pid, pattern, ring, true) {
                Some(f) => asking.push(f),
                None => {
                    // The Worker arm: no remote subscribe. Not asked again; the timers hold.
                    self.bells.borrow_mut().insert(pid.to_string(), Bell::Failed(f64::INFINITY));
                    return;
                }
            }
        }
        self.bells.borrow_mut().insert(pid.to_string(), Bell::Asking);
        let (bells, rung, pid) = (self.bells.clone(), self.rung.clone(), pid.to_string());
        crate::adapters::entity::dispatch_ext::run_local(async move {
            let mut held = Vec::new();
            let mut failed = None;
            for f in asking {
                match f.await {
                    Ok(h) => held.push(h),
                    Err(e) => failed = Some(e),
                }
            }
            let mut bells = bells.borrow_mut();
            if !bells.contains_key(&pid) {
                return; // no longer managed: what was held drops, unsubscribing
            }
            match failed {
                None => {
                    bells.insert(pid.clone(), Bell::Held { _subscriptions: held });
                    // What changed before the subscriptions took is read now.
                    rung.lock().unwrap_or_else(|p| p.into_inner()).insert(pid);
                }
                Some(e) => {
                    tracing::debug!(peer = %pid, error = %e, "ledger: not followed on this peer; read on its timer");
                    bells.insert(pid, Bell::Failed(now_ms));
                }
            }
        });
    }
}

/// The banner's element id — one banner, replaced in place.
pub const BANNER_ID: &str = "device-auth-banner";

/// ⭐⭐ **The peers whose Requests this app shows: every peer it has read the
/// grant ledger of** (`B-376`, 12-13 (e)).
///
/// The population is the mirror itself: an observation under
/// [`backend_auth_prefix`](crate::app_paths::backend_auth_prefix) exists for a
/// peer exactly when a read of its ledger was ADMITTED (a refusal removes it,
/// `authorization.rs`). ⛔ **Never *which peer is the desktop's backend*** —
/// that question was asked of the Tauri IPC, so a browser holding the same
/// grant over the same connection never saw the screen. Administering a peer
/// is a caller holding grants (arch `AD-19`); the window over B and a browser
/// paired with B are one case. The banner and Connections both iterate this
/// list (`AP83`).
pub fn managed_peers(peers: &Peers, system_pid: &str) -> Vec<String> {
    let prefix = crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, system_pid);
    let mut out: Vec<String> = peers
        .tree_listing(system_pid, &prefix)
        .into_iter()
        .filter_map(|e| {
            let seg = e.path.strip_prefix(&prefix)?;
            (!seg.is_empty() && !seg.contains('/')).then(|| seg.to_string())
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// ⭐ **The handle a computer's manager grant names: this app's system peer** — what *Give* / *Take back
/// full access* is sent with, wherever it is pressed (Connections' Requests, My Peers' panel,
/// Permissions). One home, so no window decides whose handle a grant change goes out on.
pub fn manager_dispatch(peers: &Peers) -> Option<crate::adapters::entity::dispatch_handle::DispatchHandle> {
    peers.primary_dispatch_handle()
}

/// One peer a computer this app manages says it gave full access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullAccessHolder {
    /// The computer (native peer) that gave it.
    pub host: String,
    /// B's own key for the session (identity hex).
    pub key: String,
    /// The holder's peer id, once B's session record has been read.
    pub remote_pid: Option<String>,
}

/// ⭐ **Who holds full access, by each managed computer's own word** (its markers,
/// `BackendAuthObservation::full_access`; AUDIT-2026-12-17-a, D29) — never this
/// page's memory of having asked. Permissions lists them (`DESIGN-2026-12-21-b` §4).
pub fn full_access_holders(peers: &Peers, system_pid: &str) -> Vec<FullAccessHolder> {
    managed_peers(peers, system_pid)
        .into_iter()
        .filter_map(|host| {
            let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, system_pid, &host);
            let obs = crate::adapters::desktop::backend_auth::BackendAuthObservation::from_entity(&peers.get_entity(system_pid, &path)?);
            Some(
                obs.rows
                    .iter()
                    .filter(|r| obs.full_access.contains(&r.peer_id))
                    .map(|r| FullAccessHolder { host: host.clone(), key: r.peer_id.clone(), remote_pid: r.remote_pid.clone() })
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
}

/// **Who to ask whether we may read their ledger**: the remote peers the
/// system peer is connected to NOW, by the kernel's liveness record. This
/// app's own peers are never asked.
pub fn connected_remotes(peers: &Peers, system_pid: &str) -> Vec<String> {
    crate::adapters::connectivity::peer_liveness::read_peer_liveness(peers, system_pid)
        .into_iter()
        .filter(|r| r.status.is_connected())
        .map(|r| r.remote_pid)
        .filter(|pid| pid != system_pid && !peers.has_peer_context(pid) && !peers.is_backend_hosted(pid))
        .collect()
}

/// ⭐⭐ **The Requests: the one list the banner counts and Connections shows**
/// (`REFERENCE-CONNECTIONS-UI` §5; `AP83`, *counts and shows must agree*).
///
/// A request is a connection to `backend_pid` that is **live now**, sees nothing
/// yet, **and** that nobody has answered: not ignored, not named (a named peer is
/// somebody you know, and lives under Known peers), and not one of this app's own
/// peers (this tab's peer is never a request). The row's peer id is `None` until
/// the desktop's session record has been read (`peer_auth::peer_id_from_session`).
///
/// ⛔ **Live, by the kernel's liveness record** (`peer_auth::STATUS_PREFIX`). B's
/// session records are everyone who ever connected; read as requests, they put
/// eight past connections on the operator's desktop (11-30 (i)). The ones that
/// are not live are [`earlier`]'s.
///
/// ⚠ **Empty covers two situations and that is correct here**: nobody is waiting,
/// and we have not managed to look. Both mean *do not tell the person somebody is
/// waiting*: the honest direction for a banner. The read's own error is shown
/// where it can be acted on.
pub fn requests(peers: &Peers, system_pid: &str, backend_pid: &str) -> Vec<crate::adapters::desktop::peer_auth::PeerAuthRow> {
    unanswered(peers, system_pid, backend_pid).into_iter().filter(|r| r.live).collect()
}

/// **Connected to this desktop before**: unanswered connections B is not
/// connected to now. Not requests (nobody is waiting) and not counted by the
/// banner, but still a peer a person may name, share with or ignore, so they are
/// listed, folded, below the Requests.
pub fn earlier(peers: &Peers, system_pid: &str, backend_pid: &str) -> Vec<crate::adapters::desktop::peer_auth::PeerAuthRow> {
    unanswered(peers, system_pid, backend_pid).into_iter().filter(|r| !r.live).collect()
}

/// Connections to `backend_pid` that see nothing and nobody has answered.
fn unanswered(peers: &Peers, system_pid: &str, backend_pid: &str) -> Vec<crate::adapters::desktop::peer_auth::PeerAuthRow> {
    let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, system_pid, backend_pid);
    let Some(obs) = peers
        .get_entity(system_pid, &path)
        .map(|e| crate::adapters::desktop::backend_auth::BackendAuthObservation::from_entity(&e))
    else {
        return Vec::new();
    };
    let ours = peers.peer_ids();
    obs.pending()
        .filter(|r| !crate::adapters::connectivity::connections::is_ignored(peers, &r.peer_id))
        .filter(|r| match &r.remote_pid {
            Some(pid) => {
                pid != system_pid
                    && !ours.iter().any(|p| p == pid)
                    && crate::adapters::connectivity::connections::read_name(peers, pid).is_none()
            }
            None => true,
        })
        .cloned()
        .collect()
}

/// How many [`requests`] one peer has.
pub fn pending_count(peers: &Peers, system_pid: &str, backend_pid: &str) -> usize {
    requests(peers, system_pid, backend_pid).len()
}

/// How many [`requests`] there are across every [`managed_peers`]: what the
/// banner says.
pub fn pending_total(peers: &Peers, system_pid: &str) -> usize {
    managed_peers(peers, system_pid).iter().map(|b| pending_count(peers, system_pid, b)).sum()
}

/// **The peers that refused the last read of their ledger** (401/403), shared
/// between the watcher's cadence and the refresh task that learns it. In
/// memory on purpose: it only paces the next question, and a reload asks again.
#[derive(Clone, Default)]
pub struct Refusals(std::rc::Rc<std::cell::RefCell<std::collections::BTreeSet<String>>>);

impl Refusals {
    pub fn refused(&self, pid: &str) {
        self.0.borrow_mut().insert(pid.to_string());
    }
    pub fn admitted(&self, pid: &str) {
        self.0.borrow_mut().remove(pid);
    }
    pub fn contains(&self, pid: &str) -> bool {
        self.0.borrow().contains(pid)
    }
}

/// **The cadence decision, pure.** Which peers to read now, and stamps each in
/// `last`.
///
/// - a peer we manage (`managed`, with *somebody is waiting* per peer): fast
///   while somebody waits, backed off when nobody does, and asked **whether or
///   not it is connected**, so a dead link surfaces as the read failing;
/// - a connected peer we do not manage yet: asked at once, then on the idle
///   cadence, or [`REFRESH_MS_REFUSED`] after it refused;
/// - ⭐ **a peer whose grant to us changed** (`regranted`: the held token
///   `grant_follower` recorded is not the one last seen): asked NOW, whatever
///   its cadence, and its refusal forgotten — a grant is followed, never sampled
///   (AUDIT-2026-12-17-a). The timers above are the net under a silent doorbell.
/// - ⭐ **a managed peer whose ledger is followed** ([`LedgerBells`]): read when
///   it rings (`rung`), at once, and otherwise only every [`REFRESH_MS_FOLLOWED`].
#[allow(clippy::too_many_arguments)]
fn reads_due(
    now: f64,
    managed: &[(String, bool)],
    connected: &[String],
    regranted: &[String],
    followed: &[String],
    rung: &[String],
    refusals: &Refusals,
    last: &mut std::collections::HashMap<String, f64>,
) -> Vec<String> {
    for pid in regranted {
        refusals.admitted(pid);
        last.remove(pid);
    }
    for pid in rung {
        last.remove(pid);
    }
    let mut targets: Vec<(&str, f64)> = managed
        .iter()
        .map(|(pid, waiting)| {
            let interval = if followed.contains(pid) {
                REFRESH_MS_FOLLOWED
            } else if *waiting {
                REFRESH_MS_ACTIVE
            } else {
                REFRESH_MS_IDLE
            };
            (pid.as_str(), interval)
        })
        .collect();
    for pid in connected {
        if targets.iter().any(|(p, _)| p == pid) {
            continue;
        }
        let interval = if refusals.contains(pid) { REFRESH_MS_REFUSED } else { REFRESH_MS_IDLE };
        targets.push((pid.as_str(), interval));
    }
    let mut due = Vec::new();
    for (pid, interval) in targets {
        let fresh = last.get(pid).is_some_and(|t| now - t < interval);
        if !fresh {
            last.insert(pid.to_string(), now);
            due.push(pid.to_string());
        }
    }
    // A peer neither managed nor connected is forgotten, so it is asked at
    // once when it comes back.
    last.retain(|p, _| managed.iter().any(|(m, _)| m == p) || connected.iter().any(|c| c == p));
    due
}

/// The app-lifetime watcher: who to ask, when to ask, and what the answer means
/// for the banner.
pub struct PendingDevices {
    /// The system peer — the **caller**, whose grants the read rides and whose
    /// tree holds the mirror.
    system_pid: String,
    /// Epoch ms of the last read asked of each peer.
    last_read: std::collections::HashMap<String, f64>,
    /// Who refused the last read; written by the refresh task.
    refusals: Refusals,
    /// ⛔ D27 — the subscription that makes [`pending_count`]'s synchronous read
    /// answer at all on the Worker arm. See the module note.
    #[allow(dead_code)] // held for its subscription, never read
    watch: crate::adapters::entity::window_watch::WindowWatch,
    /// What the banner last said, so an unchanged count is not a DOM rewrite
    /// every frame.
    shown: Option<usize>,
    /// The held token last seen per remote (`grant_follower`), so a changed one makes its read due now.
    held_seen: std::collections::HashMap<String, String>,
    /// Each managed peer's ledger, followed ([`LedgerBells`]).
    #[cfg(target_arch = "wasm32")]
    ledger: LedgerBells,
    /// ⛔ **The review button's closure, OWNED.** `Closure::forget()` leaks
    /// permanently (D12 / AP1) and the banner lives outside the shadow root, so
    /// there is no `DomCtx.closures` to put it in — this field is that. Replaced
    /// on every rebuild, so the previous one drops with it.
    #[cfg(target_arch = "wasm32")]
    review_closure: Option<wasm_bindgen::closure::Closure<dyn FnMut()>>,
}

impl PendingDevices {
    /// Subscribe what the count and the cadence read, on the system peer, and
    /// start asking.
    pub fn new(peers: &Peers) -> Self {
        let system_pid = peers.system_peer_id().to_string();
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        peers.watch_prefix(
            &mut watch,
            &system_pid,
            crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &system_pid),
        );
        // `requests` also reads who is named and who is ignored: an Ignore or a
        // name has to take the banner down without a window open.
        peers.watch_prefix(&mut watch, &system_pid, crate::app_paths::peer_names_prefix(crate::app_paths::APP_ID, &system_pid));
        peers.watch_prefix(&mut watch, &system_pid, crate::app_paths::ignored_peers_prefix(crate::app_paths::APP_ID, &system_pid));
        // …and who is connected, which is who gets asked (`connected_remotes`).
        peers.watch_prefix(
            &mut watch,
            &system_pid,
            crate::adapters::connectivity::peer_liveness::peer_status_prefix(&system_pid),
        );
        // …and what we hold on each (`grant_follower`): a changed grant is read at once (D27).
        peers.watch_prefix(&mut watch, &system_pid, crate::app_paths::held_grants_prefix(crate::app_paths::APP_ID, &system_pid));
        Self {
            system_pid,
            last_read: std::collections::HashMap::new(),
            refusals: Refusals::default(),
            watch,
            shown: None,
            held_seen: std::collections::HashMap::new(),
            #[cfg(target_arch = "wasm32")]
            ledger: LedgerBells::default(),
            #[cfg(target_arch = "wasm32")]
            review_closure: None,
        }
    }

    /// The refusal record the refresh task writes.
    pub fn refusals(&self) -> Refusals {
        self.refusals.clone()
    }

    /// `(caller, peer)` for every read to fire now ([`reads_due`]).
    #[cfg(target_arch = "wasm32")]
    pub fn due(&mut self, peers: &Peers) -> Vec<(String, String)> {
        let managed: Vec<(String, bool)> = managed_peers(peers, &self.system_pid)
            .into_iter()
            .map(|b| {
                let waiting = pending_count(peers, &self.system_pid, &b) > 0;
                (b, waiting)
            })
            .collect();
        let connected = connected_remotes(peers, &self.system_pid);
        let mut regranted = Vec::new();
        for pid in managed.iter().map(|(p, _)| p).chain(connected.iter()) {
            let Some(token) = crate::adapters::connectivity::grant_follower::held_token(peers, &self.system_pid, pid) else { continue };
            if self.held_seen.get(pid) != Some(&token) {
                self.held_seen.insert(pid.clone(), token);
                regranted.push(pid.clone());
            }
        }
        let now = js_sys::Date::now();
        let names: Vec<String> = managed.iter().map(|(p, _)| p.clone()).collect();
        let (followed, rung) = self.ledger.tick(peers, &self.system_pid, &names, now);
        reads_due(now, &managed, &connected, &regranted, &followed, &rung, &self.refusals, &mut self.last_read)
            .into_iter()
            .map(|b| (self.system_pid.clone(), b))
            .collect()
    }

    /// Draw, update or remove the banner. Called every frame; a write happens
    /// only when the count changed.
    ///
    /// `on_review` is what the banner's *Review* button does. The caller (the
    /// shell) says which window that opens: this module watches the fact and
    /// draws the banner, and knows no window (`PLAN-2026-11-20-a` P4).
    #[cfg(target_arch = "wasm32")]
    pub fn show_banner(&mut self, peers: &Peers, on_review: std::rc::Rc<dyn Fn()>) {
        let n = pending_total(peers, &self.system_pid);
        if self.shown == Some(n) {
            return;
        }
        self.shown = Some(n);
        self.review_closure = render_banner(n, on_review);
    }
}

/// The notification — present while somebody is waiting, **gone when nobody
/// is**, never dismissed. ⛔ **In the notification centre, counted by the bell,
/// and NOT a bar across the top** (operator 12-21: it showed through everywhere, and it belongs in the
/// notification system). Its button OPENS
/// the window the decision lives in.
#[cfg(target_arch = "wasm32")]
fn render_banner(
    pending: usize,
    on_review: std::rc::Rc<dyn Fn()>,
) -> Option<wasm_bindgen::closure::Closure<dyn FnMut()>> {
    use crate::adapters::browser::notice_centre;
    if pending == 0 {
        notice_centre::remove_needing(BANNER_ID);
        return None;
    }
    notice_centre::show_needing(
        BANNER_ID,
        &crate::i18n::t("notice.device_waiting_label", &[]),
        &crate::i18n::t("deviceauth.connected", &[]),
        (&crate::i18n::t("deviceauth.review", &[]), "device-auth-review"),
        &[("data-pending", pending.to_string()), ("data-field", "device-auth-banner".to_string())],
        on_review,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::desktop::backend_auth::BackendAuthObservation;
    use crate::adapters::desktop::peer_auth::{AuthState, PeerAuthRow};

    const BACKEND: &str = "2KBackend";

    fn seed(peers: &Peers, sys: &str, rows: Vec<PeerAuthRow>) {
        let obs = BackendAuthObservation::ok(BACKEND, rows);
        peers.seed_write(
            sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, sys, BACKEND),
            obs.to_entity(),
        );
    }

    /// ⭐⭐ **The count the banner is built on, including the two zeroes.**
    ///
    /// `0` must come out of *nobody is waiting* and out of *we could not look*,
    /// because a banner is a claim about another party: saying somebody is
    /// waiting when the read failed would be inventing a device.
    #[tokio::test]
    async fn the_pending_count_is_the_mirrors_pending_rows_and_a_failed_look_is_zero() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();

        // Nothing read yet.
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0, "an absent mirror invented a device");

        seed(
            &peers,
            &sys,
            vec![
                PeerAuthRow { peer_id: "aa".into(), state: AuthState::Pending, live: true, ..Default::default() },
                PeerAuthRow { peer_id: "bb".into(), state: AuthState::Authorized, live: true, ..Default::default() },
                PeerAuthRow { peer_id: "cc".into(), state: AuthState::Pending, live: true, ..Default::default() },
            ],
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 2, "authorized rows were counted as waiting");

        // Every device authorized ⇒ nothing to say.
        seed(&peers, &sys, vec![PeerAuthRow { peer_id: "aa".into(), state: AuthState::Authorized, live: true, ..Default::default() }]);
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0);

        // A failed read is a mirror with an error and no rows — and it is still
        // zero here, never "somebody is waiting".
        peers.seed_write(
            &sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, BACKEND),
            BackendAuthObservation::failed(BACKEND, "the link is down").to_entity(),
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0, "a failed look claimed a device");

        // …and an entity of another type at that path is not an observation.
        peers.seed_write(
            &sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, BACKEND),
            entity_entity::Entity::new("app/something-else", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![])))
                .unwrap(),
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0);
    }

    /// ⭐⭐ **Ignore, a name, and this app's own peer each take a row off the
    /// Requests, and the banner's count with it** (`AP83`: the count and the list
    /// are one function, so they cannot disagree).
    #[tokio::test]
    async fn ignored_named_and_own_peers_are_not_requests_and_not_counted() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let row = |hex: &str, pid: Option<&str>| PeerAuthRow {
            peer_id: hex.into(),
            state: AuthState::Pending,
            remote_pid: pid.map(String::from),
            live: true,
            ..Default::default()
        };
        seed(
            &peers,
            &sys,
            vec![
                row("aa", Some("2KAna")),
                row("bb", Some("2KBo")),
                row("cc", None),
                row("dd", Some(&sys)),
                row("ee", Some("2KEve")),
            ],
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 4, "this app's own peer was a request");
        let w = crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers);
        w.ignore("bb");
        w.set_name("2KEve", "Eve");
        tokio::task::yield_now().await;
        let left: Vec<String> = requests(&peers, &sys, BACKEND).into_iter().map(|r| r.peer_id).collect();
        assert_eq!(left, vec!["aa".to_string(), "cc".to_string()], "an ignored or a named peer is still a request");
        assert_eq!(pending_count(&peers, &sys, BACKEND), left.len(), "the banner counts a different list from the one shown");
    }

    /// ⭐⭐ **A request is somebody connected NOW** (11-30 (i)). B's session
    /// records are everyone who ever connected; the ones B is not connected to
    /// are *earlier*, listed but never counted, so the banner says nobody is
    /// waiting when nobody is.
    #[tokio::test]
    async fn only_a_live_connection_is_a_request_and_the_rest_are_earlier() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let row = |hex: &str, live: bool| PeerAuthRow { peer_id: hex.into(), live, ..Default::default() };
        seed(&peers, &sys, vec![row("aa", true), row("bb", false), row("cc", false)]);
        let keys = |rows: Vec<PeerAuthRow>| rows.into_iter().map(|r| r.peer_id).collect::<Vec<_>>();
        assert_eq!(keys(requests(&peers, &sys, BACKEND)), ["aa"], "a past connection was a request");
        assert_eq!(pending_count(&peers, &sys, BACKEND), 1, "the banner counted somebody who is not there");
        assert_eq!(keys(earlier(&peers, &sys, BACKEND)), ["bb", "cc"], "a past connection vanished instead of moving down");
        crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers).ignore("bb");
        tokio::task::yield_now().await;
        assert_eq!(keys(earlier(&peers, &sys, BACKEND)), ["cc"], "Ignore does not reach an earlier connection");
    }

    /// ⛔ **D27, as a gate on the construction rather than on the symptom.** The
    /// watcher subscribes the prefix it reads, on the system peer — without it
    /// the Worker arm's synchronous read answers empty and the banner appears
    /// only when the window a person has not opened is open.
    #[tokio::test]
    async fn the_watcher_subscribes_the_prefix_its_count_reads() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let watcher = PendingDevices::new(&peers);
        assert_eq!(watcher.system_pid, sys, "the mirror lives on the CALLER's tree");
        assert!(watcher.last_read.is_empty(), "nothing has been asked yet");
        // The subscribed prefix is the one the path sits under — derived from
        // the same builders, so a prefix move cannot leave this behind.
        let prefix = crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys);
        let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, BACKEND);
        assert!(path.starts_with(&prefix), "{path} is not under {prefix}");
    }

    /// ⭐⭐ **`B-376`: the peers this app manages are the mirror's, never *which
    /// peer the desktop says is its backend*.** Two peers whose ledgers were
    /// read are both managed, with no IPC and no `is_tauri()` anywhere on the
    /// road, and the banner counts the Requests of both (`AP83`).
    #[tokio::test]
    async fn every_peer_whose_ledger_was_read_is_managed_and_the_banner_counts_them_all() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        assert!(managed_peers(&peers, &sys).is_empty(), "a peer nobody read was managed");
        assert_eq!(pending_total(&peers, &sys), 0);
        let waiting = |hex: &str| PeerAuthRow { peer_id: hex.into(), state: AuthState::Pending, live: true, ..Default::default() };
        for (backend, rows) in [("2KDesk", vec![waiting("aa")]), ("2KServer", vec![waiting("bb"), waiting("cc")])] {
            peers.seed_write(
                &sys,
                crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, backend),
                BackendAuthObservation::ok(backend, rows).to_entity(),
            );
        }
        assert_eq!(managed_peers(&peers, &sys), ["2KDesk", "2KServer"]);
        assert_eq!(pending_total(&peers, &sys), 3, "the banner counted one peer's Requests, not every managed peer's");
    }

    /// ⭐ **Who is asked, and how often** (`reads_due`). A managed peer is read
    /// connected or not (a dead link must surface as a failed read); a connected
    /// peer we do not manage is asked at once, and after a refusal only every
    /// [`REFRESH_MS_REFUSED`]; a peer that is neither is forgotten, so it is
    /// asked at once when it comes back.
    #[test]
    fn a_connected_peer_is_asked_at_once_a_refusal_slows_it_and_a_managed_peer_is_read_regardless() {
        let mut last = std::collections::HashMap::new();
        let refusals = Refusals::default();
        let managed = vec![("2KDesk".to_string(), false)];
        let connected = vec!["2KAna".to_string()];

        let mut due = reads_due(0.0, &managed, &connected, &[], &[], &[], &refusals, &mut last);
        due.sort();
        assert_eq!(due, ["2KAna", "2KDesk"], "the managed peer (not connected) or the new connection was not asked");
        assert!(reads_due(1_000.0, &managed, &connected, &[], &[], &[], &refusals, &mut last).is_empty(), "asked every frame");

        // Ana refuses; the desktop has somebody waiting.
        refusals.refused("2KAna");
        let busy = vec![("2KDesk".to_string(), true)];
        assert_eq!(reads_due(REFRESH_MS_ACTIVE + 1.0, &busy, &connected, &[], &[], &[], &refusals, &mut last), ["2KDesk"]);
        let t = REFRESH_MS_IDLE + 1.0;
        assert_eq!(reads_due(t, &busy, &connected, &[], &[], &[], &refusals, &mut last), ["2KDesk"], "a refused peer was asked on the idle cadence");
        let mut again = reads_due(REFRESH_MS_REFUSED + 1.0, &busy, &connected, &[], &[], &[], &refusals, &mut last);
        again.sort();
        assert_eq!(
            again,
            ["2KAna", "2KDesk"],
            "a refused peer was never asked again: a grant conferred later would never be seen"
        );

        // Ana leaves; when she is back she is asked at once.
        reads_due(REFRESH_MS_REFUSED + 2.0, &busy, &[], &[], &[], &[], &refusals, &mut last);
        assert!(!last.contains_key("2KAna"), "a peer that left kept its timer");
        let back = reads_due(REFRESH_MS_REFUSED + 3.0, &busy, &connected, &[], &[], &[], &refusals, &mut last);
        assert_eq!(back, ["2KAna"], "a peer that came back waited out its old timer");
    }

    /// ⭐ **A grant that changed is read at once** (AUDIT-2026-12-17-a): the operator's browser was
    /// refused, then given full access, and waited out [`REFRESH_MS_REFUSED`] — ten minutes of a
    /// window saying it may not read. A changed held grant makes the read due now and forgets the
    /// refusal.
    #[test]
    fn a_changed_grant_is_read_at_once_and_its_refusal_forgotten() {
        let mut last = std::collections::HashMap::new();
        let refusals = Refusals::default();
        let connected = vec!["2KDesk".to_string()];
        assert_eq!(reads_due(0.0, &[], &connected, &[], &[], &[], &refusals, &mut last), ["2KDesk"]);
        refusals.refused("2KDesk");
        assert!(reads_due(REFRESH_MS_IDLE + 1.0, &[], &connected, &[], &[], &[], &refusals, &mut last).is_empty(), "refused, and asked anyway");
        let regranted = vec!["2KDesk".to_string()];
        assert_eq!(
            reads_due(REFRESH_MS_IDLE + 2.0, &[], &connected, &regranted, &[], &[], &refusals, &mut last),
            ["2KDesk"],
            "⛔ a grant changed and the page waited out its refusal back-off"
        );
        assert!(!refusals.contains("2KDesk"), "the old refusal outlived the grant that replaced it");
    }

    /// Who is asked is who the SYSTEM peer is connected to now, by the
    /// kernel's record — never a disconnected one, never this app's own.
    #[tokio::test]
    async fn the_peers_asked_are_the_system_peers_live_connections() {
        use entity_peer::peer_status::{PeerStatusData, PEER_STATUS_CONNECTED, PEER_STATUS_DISCONNECTED};
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let status = |pid: &str, st: &str, hex: &str| {
            let d = PeerStatusData::bare(pid, st);
            peers.seed_write(
                &sys,
                format!("{}{hex}", crate::adapters::connectivity::peer_liveness::peer_status_prefix(&sys)),
                d.to_entity(),
            );
        };
        status("2KDesk", PEER_STATUS_CONNECTED, "01");
        status("2KGone", PEER_STATUS_DISCONNECTED, "02");
        status(&sys, PEER_STATUS_CONNECTED, "03");
        assert_eq!(connected_remotes(&peers, &sys), ["2KDesk"]);
    }

    /// ⭐ **A followed ledger is quiet until it changes** (12-17: an idle desktop read B every 7.5 s).
    /// Followed, the peer is read when it rings and otherwise only on the backstop; unfollowed, the
    /// timers hold as before.
    #[test]
    fn a_followed_ledger_is_read_when_it_rings_and_not_on_the_timer() {
        let refusals = Refusals::default();
        let mut last = std::collections::HashMap::new();
        let busy = vec![("2KDesk".to_string(), true)];
        let followed = vec!["2KDesk".to_string()];
        assert_eq!(reads_due(0.0, &busy, &[], &[], &followed, &[], &refusals, &mut last), ["2KDesk"]);
        for t in [REFRESH_MS_ACTIVE + 1.0, REFRESH_MS_IDLE + 1.0, REFRESH_MS_FOLLOWED - 1.0] {
            assert!(reads_due(t, &busy, &[], &[], &followed, &[], &refusals, &mut last).is_empty(), "sampled at {t} ms though followed");
        }
        let rung = vec!["2KDesk".to_string()];
        assert_eq!(reads_due(REFRESH_MS_FOLLOWED - 0.5, &busy, &[], &[], &followed, &rung, &refusals, &mut last), ["2KDesk"], "rang and was not read");
        assert_eq!(reads_due(2.0 * REFRESH_MS_FOLLOWED, &busy, &[], &[], &followed, &[], &refusals, &mut last), ["2KDesk"], "the backstop");
        // Not followed (the Worker arm, a refused subscribe): the fast timer, as before.
        let mut last = std::collections::HashMap::new();
        reads_due(0.0, &busy, &[], &[], &[], &[], &refusals, &mut last);
        assert_eq!(reads_due(REFRESH_MS_ACTIVE + 1.0, &busy, &[], &[], &[], &[], &refusals, &mut last), ["2KDesk"]);
    }

    /// The patterns cover each prefix's subtree, on the managed peer, and the settings record exactly.
    #[test]
    fn the_ledger_patterns_are_the_managed_peers() {
        let p = ledger_patterns("2KB");
        assert!(p.iter().all(|x| x.starts_with("/2KB/")), "{p:?}");
        assert!(p.contains(&"/2KB/system/peer/status/*".to_string()), "{p:?}");
        assert!(p.contains(&"/2KB/system/capability/policy/*".to_string()), "{p:?}");
        assert!(p.contains(&entity_browser_host_settings::record_path("2KB")), "{p:?}");
    }
}
