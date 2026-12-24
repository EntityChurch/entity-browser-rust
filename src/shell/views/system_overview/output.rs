//! Render-ready output for the System Overview window. Pure data — the DOM
//! renderer (`crate::shell::dom::system_overview`) consumes this without touching the
//! model or `Peers`.

/// Backend identity + lifecycle for the status panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendStatusView {
    /// Full Base58 peer id.
    pub peer_id: String,
    /// First 12 chars, for a compact display.
    pub short_id: String,
    /// Lifecycle string from the backend (`running` / `stopped` / …).
    pub status: String,
    /// WS listen / connect address, when running.
    pub ws_addr: Option<String>,
    /// Whether this backend is serving `system/signaling` right now — i.e.
    /// whether browsers on this LAN can rendezvous through it.
    ///
    /// From the IPC poll, which reports the **running** peer rather than the
    /// persisted setting: the handler mounts at build time, so a peer started
    /// before the toggle was flipped is configured to serve and is not serving.
    pub signaling_node: bool,
    /// The internet-reachable address a router is forwarding to this backend.
    /// Only ever an address that works right now — it is withdrawn the moment a
    /// renewal fails, so a surface may render it without qualification.
    pub external_addr: Option<String>,
    /// Whether we are asking a router at all. `true` with `external_addr: None`
    /// is the ordinary case on most routers, not an error.
    pub port_mapping: bool,
    /// Why there is no address, when there is a reason worth showing.
    pub port_mapping_note: Option<String>,
    /// Whether the manager may open a shell here now: `host/process` served and granted (`B-375`).
    pub terminal: bool,
    /// The program that grant names, while it does.
    pub terminal_program: Option<String>,
    /// This computer has no terminal to offer (Windows): no row, no switch.
    pub terminal_unavailable: bool,
    /// ⭐ **What this computer calls itself** (`B-441`), as its settings record says: `None` before the
    /// record is read (no field — there is nothing to ask yet), `Some("")` when it names itself nothing.
    /// Every peer that connects reads it (the standing floor) and shows it beside the key.
    pub own_name: Option<String>,
}

/// The *Problems* section — Entity Doctor's checks: the panel of *My Peers'*
/// own row for this page's peer ([`HereCard`]), never a window of their own
/// (`doctor.rs`, "Where this appears").
///
/// `ran` is not decoration and is not the same as `findings.is_empty()`: an
/// empty list before the first run and an empty list after a clean run are the
/// same value and opposite facts. The renderer shows *"Checking…"* for one and
/// *"No problems found"* for the other, and it can only tell them apart from
/// this flag.
#[derive(Debug, Clone, Default)]
pub struct HealthView {
    /// Whether the checks have completed at least once this window-open.
    pub ran: bool,
    /// Whether a run is in flight **right now**. Orthogonal to `ran`: on a
    /// re-check both are true, and the renderer keeps showing the last answer
    /// while saying it is looking again.
    pub checking: bool,
    /// Every finding, including the clear ones — the renderer decides what to
    /// show. Handing it only the problems would make "quiet when healthy" a
    /// property of the model, where nothing can see it change.
    pub findings: Vec<crate::shell::doctor::Finding>,
    /// What the last applied remedy reported, if one was applied this session.
    pub remedy_message: Option<String>,
    /// Whether the *what was checked* roster is expanded. Held in the model
    /// rather than by a native `<details>` so a repaint cannot collapse it
    /// under a reader — see the field's note on `HealthState`.
    pub checks_open: bool,
}

/// The **Native peer** switch: does this desktop run its native peer. The
/// desktop IS that peer (operator, 2026-11-12 and 2026-11-26) — on by default,
/// started by Tauri at launch — so off is the person's choice and is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativePeerSwitch {
    /// The persisted setting.
    pub enabled: bool,
    /// Whether it is running right now; enabled-and-stopped is a fault.
    pub running: bool,
    /// This window's system peer — seeded as the native peer's manager when it
    /// is switched on.
    pub manager_pid: String,
    /// Whether closing this window leaves the native peer running (the tray is
    /// up) or quits the desktop.
    pub tray_up: bool,
    /// Switched on (`true`) or off and not yet reported back: the row says so and offers no button.
    pub applying: Option<bool>,
}

/// Everything the System Backend window renders.
#[derive(Clone, Debug)]
pub struct SystemOverviewOutput {
    /// The native-peer switch, from the IPC poll; `None` until polled or when
    /// no system backend has been provisioned.
    pub native_peer: Option<NativePeerSwitch>,
    /// The `system-backend` peer, once polled; `None` if not fetched yet or
    /// (unexpectedly) not provisioned.
    pub backend: Option<BackendStatusView>,
    /// Whether the backend list has been polled at least once — lets the view
    /// distinguish "loading…" from "not provisioned".
    pub fetched: bool,
    /// Whether S is connected to B (from the connections registry).
    pub connected: bool,
    /// Whether the S→B auto-connect is armed and actively dialing (transport not
    /// up yet). When `true` and `!connected`, the link chip reads "Connecting…"
    /// rather than "Offline" — the boot provision→dial→handshake window reads as
    /// progress, not breakage. `false` once connected or after the dial burst is
    /// exhausted (genuine Offline).
    pub dialing: bool,
    /// The backend's shared-files directory on disk;
    /// `None` until fetched. Answers "where do shared files actually live".
    pub share_path: Option<String>,
    /// Current backend log level (`off`/…/`trace`) — the level control's
    /// selected value. Empty until fetched.
    pub log_level: String,
    /// Tailed lines of B's native `tracing` output, oldest first.
    pub log_lines: Vec<String>,
    /// Whether we're in the desktop app (backend visibility requires Tauri).
    /// `false` in a plain browser → the view shows a desktop-only note.
    pub tauri: bool,
    /// Whether another device on this network can load the app from this
    /// desktop, and whether it arrives already knowing the rendezvous.
    pub app_server: AppServerView,
    /// What the last settings change answered, when there is something to say (refused, or B is
    /// restarting to apply it).
    pub settings_notice: Option<String>,
    /// What the last *Save* of the computer's own name said: *Saving…*, *Saved*, or why not.
    pub name_notice: Option<(String, bool)>,
    /// The setting asked for and not yet in effect by B's record: its row reads *turning on/off*
    /// and offers no button until it is.
    pub applying: Option<entity_browser_host_settings::Setting>,
    /// The log section is open. Display state, held by the model so a poll's repaint cannot fold it
    /// under a reader.
    pub log_open: bool,
    /// ⭐ **Every peer this one knows of** (`B-422`): computers first, then browsers, then the unread.
    pub my_peers: Vec<PeerCard>,
    /// The selected peer has no management panel here, and why (an i18n key): a browser, a computer
    /// that gave us no access, or one not asked yet. `None` when the panel below is its own.
    pub selected_note: Option<&'static str>,
    /// ⭐ **The peer this page runs, the one you are using** — *You* on the map, and the one the checks
    /// are about.
    pub here: HereCard,
    /// ⭐ The map of the peers that matter now: live, named by you, or managed by you.
    pub map: PeerMap,
    /// The same map as an indented tree, top to bottom, for a phone: three columns scaled to a phone's width
    /// drew 13 px names at about 7 px (operator 12-21 (e)). The stylesheet shows one of the two.
    pub map_narrow: PeerMap,
    /// ⭐ Every other peer this app has a record of, folded under the map.
    pub seen_before: Vec<SeenRow>,
    /// Is *Seen before* unfolded? Display state.
    pub seen_open: bool,
    /// The picked peer's acts; `None` for *You*.
    pub picked_acts: Option<PickedActs>,
}

/// ⭐⭐ **This page's own peer on *My Peers* — *You* on the map — and its panel is the checks**
/// (operator 12-21: *"check this peer … when you run it local, you get information about local"*; NOT
/// System Monitor, which is the task monitor). The three checks (`doctor.rs`) are this peer's beliefs
/// about the world, so they are a fact about ONE peer: a badge on its node, its panel when clicked.
/// ⛔ **Never picked by itself** (operator 12-21 (c): *"pops in right in the middle"*).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HereCard {
    /// Its panel (the checks) is the one shown below.
    pub selected: bool,
    /// The desktop app's window, not a browser tab: the row says *This window*.
    pub desktop: bool,
    /// The name this peer gives itself (`B-441`), as its own profile holds it.
    pub self_name: Option<String>,
    /// *Name…* on this peer, open.
    pub name_form: Option<crate::shell::views::peer_connections::output::NameForm>,
    /// This peer's id, what *Name…* names.
    pub peer_id: String,
    /// What the last *Save* of its name said: *Saving…*, *Saved* or *Not saved* (and whether it failed).
    pub notice: Option<(String, bool)>,
}

/// The "serve the app from here" row.
///
/// **Four** states, deliberately not two and no longer three. Collapsing
/// `Serving` and `ServingUnprovisioned` into one "on" would promise *type a URL
/// and you are done* while delivering *type a URL, then add a connector by
/// hand* — the same shape of half-truth as a rendezvous row that reports the
/// persisted setting instead of what is mounted.
///
/// `Failed` was split out of `Off` on 2026-09-07, for the same reason one tier
/// down. *"You turned this off"* and *"this could not start"* are different
/// facts and they send a person to different places, and until the split a
/// failed bind rendered as a plain off switch — so the operator saw a service
/// they had not disabled, sitting off, with no reason given. Measured: a
/// leftover `make serve` held port 8081 while the desktop silently moved to an
/// ephemeral one, and the other device spent two sessions loading a three-day-old
/// build that looked like this product misbehaving.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AppServerView {
    /// Not serving, because it is switched off. Another device cannot load the
    /// app from here at all — and that is what was asked for.
    #[default]
    Off,
    /// Serving, and a visitor arrives provisioned with this desktop's
    /// rendezvous — the whole flow is "type this URL".
    Serving { url: String, node_peer_id: String },
    /// Serving, but this desktop is not a rendezvous, so a visitor gets the app
    /// and still has to be told how to reach anybody. The remedy is the
    /// Rendezvous row directly above, which is why they sit together.
    ServingUnprovisioned { url: String },
    /// It was asked to serve and could not. `detail` is the backend's own
    /// sentence, which names the port — never a generic "failed", because the
    /// whole value of this state is telling the reader *where* to look.
    Failed { detail: String },
}

impl AppServerView {
    /// Grade the IPC report into the four states.
    ///
    /// A **pure function over plain arguments, not over `AppServerInfo`** — the
    /// IPC type is `wasm32`-only, and taking it here would put this classifier
    /// out of reach of `make test`, which is where the "serving but
    /// unprovisioned" distinction is actually checked. Same native-shadow split
    /// as `WebRtcProvisioning` against the worker wire types.
    pub fn grade(
        serving: bool,
        url: Option<&str>,
        node_peer_id: Option<&str>,
        error: Option<&str>,
    ) -> Self {
        // A recorded failure outranks everything except actually serving: if a
        // socket is bound the failure is stale and the truth is on screen.
        // Ordered this way rather than checked first so a successful retry
        // cannot leave the row stuck reporting a fault it recovered from.
        if !serving {
            if let Some(detail) = error.filter(|d| !d.is_empty()) {
                return Self::Failed { detail: detail.to_string() };
            }
        }
        match (serving, url, node_peer_id) {
            (true, Some(url), Some(node)) if !url.is_empty() && !node.is_empty() => {
                Self::Serving { url: url.to_string(), node_peer_id: node.to_string() }
            }
            (true, Some(url), _) if !url.is_empty() => {
                Self::ServingUnprovisioned { url: url.to_string() }
            }
            // Serving with no URL is not a state the backend can produce — the
            // address is read back from the bound socket. If it ever were, the
            // honest answer is Off rather than a row with nothing to type.
            _ => Self::Off,
        }
    }

    /// Is a socket actually bound right now.
    ///
    /// **Stated positively, not as `!Off`.** It drives the row's toggle, so the
    /// negative spelling silently classified every state added later as
    /// *serving* — and the first one added was `Failed`, which would have shown
    /// the switch ON for a server that is not running and left flipping it OFF
    /// as the only way to retry. Caught by
    /// `a_server_that_could_not_start_is_not_reported_as_switched_off` on the
    /// commit that introduced the variant.
    pub fn is_serving(&self) -> bool {
        matches!(self, Self::Serving { .. } | Self::ServingUnprovisioned { .. })
    }

    /// The URL to hand a person, when there is one.
    pub fn url(&self) -> Option<&str> {
        match self {
            // A failure has no URL for the same reason `Off` does not: there is
            // nothing bound. The *reason* is rendered by the row; handing back
            // an address here would put a copy button on a port we are not on.
            Self::Off | Self::Failed { .. } => None,
            Self::Serving { url, .. } | Self::ServingUnprovisioned { url } => Some(url),
        }
    }
}


/// Which address a pairing line carries — the label the row renders, and the
/// only thing that distinguishes two otherwise identical commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairScope {
    /// The listener's own address. Works for another machine on this network.
    Lan,
    /// The address a router is forwarding right now. Works from anywhere —
    /// including, on most but not all routers, from this network.
    Internet,
}

/// The pairing lines this backend can offer: the literal command to run on the
/// **other** machine, per address that works from where that machine is.
///
/// Pure, and separated from the renderer deliberately. What can be wrong here is
/// the *composition* — the verb, the argument order, which address goes with
/// which label, and whether a row appears at all — and none of that is
/// observable from a native test while it lives inside `create_element` calls.
/// The DOM half is then a loop over this.
///
/// Three rules, each of which is a way to publish an instruction that fails:
///
/// - **No rendezvous, no rows.** A pairing command for a node that is off tells
///   someone to join something that will refuse them.
/// - **No address, no rows.** A stopped listener has nothing to dial.
/// - **The LAN line comes first, and the internet line only when a door is
///   actually open.** `external_addr` is `Some` for exactly *a mapping is live*
///   — never for "asked" and never for "refused" — so this cannot advertise a
///   door that is not there. When the two addresses are identical there is one
///   row, because two rows carrying the same command is not a choice.
pub fn pairing_commands(b: &BackendStatusView) -> Vec<(PairScope, String)> {
    if !b.signaling_node {
        return Vec::new();
    }
    let Some(lan) = b.ws_addr.as_deref().filter(|a| !a.is_empty()) else {
        return Vec::new();
    };
    // i18n-ignore — shell syntax, not prose: this is the literal line the
    // `connector add` verb parses, and translating it produces a command that
    // does not run.
    let cmd = |addr: &str| format!("connector add {} {}", b.peer_id, addr); // i18n-ignore
    let mut out = vec![(PairScope::Lan, cmd(lan))];
    if let Some(ext) = b.external_addr.as_deref().filter(|a| !a.is_empty() && *a != lan) {
        out.push((PairScope::Internet, cmd(ext)));
    }
    out
}

/// One step in *"how do I get another device connected to this one"*, in the
/// order to try them.
///
/// **The two are not the same tier, and rendering them as a flat pile of
/// strings is what made this card unreadable.** Opening the served URL is the
/// WHOLE flow — the browser arrives provisioned, nothing typed, no reload. The
/// pairing command is the FALLBACK, for a device that did not come from this
/// desktop's URL: it loaded the app from somewhere else, or it is already
/// running. Presenting them as two equivalent options asks the operator to
/// work out which one they are in, which is the question this card exists to
/// answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectStep {
    /// Open this URL on the other device.
    ///
    /// `provisioned` is false when the app server is up and this desktop is
    /// **not** a rendezvous — the URL still hands over a working app, and its
    /// visitor still cannot reach anybody. A surface must not present that as
    /// the finished flow; it is the same distinction [`AppServerView`]'s three
    /// states exist for, carried one layer out.
    OpenUrl { url: String, provisioned: bool },
    /// Paste this into the other machine's Shell, then reload that page.
    PasteCommand { scope: PairScope, command: String },
}

/// What to carry to the other device, best first.
///
/// Pure and separated from the renderer for [`pairing_commands`]' reason: what
/// can be wrong here is the **order** and whether a step appears at all, and
/// neither is observable from a native test while it lives inside
/// `create_element` calls.
///
/// Empty means there is nothing to carry — nothing is served and no rendezvous
/// is running — and the renderer omits the card rather than showing an empty
/// one. The remedy is the switches directly above it, which are already on
/// screen.
pub fn connect_steps(b: &BackendStatusView, s: &AppServerView) -> Vec<ConnectStep> {
    let mut out = Vec::new();
    // The URL first, always: it is the only step that needs nothing typed on
    // the far end, so an operator who reads no further has read the best one.
    if let Some(url) = s.url() {
        out.push(ConnectStep::OpenUrl {
            url: url.to_string(),
            provisioned: matches!(s, AppServerView::Serving { .. }),
        });
    }
    out.extend(
        pairing_commands(b)
            .into_iter()
            .map(|(scope, command)| ConnectStep::PasteCommand { scope, command }),
    );
    out
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    fn backend() -> BackendStatusView {
        BackendStatusView {
            peer_id: "2KNodeSevenFullBase58Id".into(),
            short_id: "2KNodeSevenF".into(),
            status: "running".into(),
            ws_addr: Some("ws://192.168.1.10:4041".into()),
            signaling_node: true,
            external_addr: None,
            port_mapping: false,
            port_mapping_note: None,
            terminal: false,
            terminal_program: None,
            terminal_unavailable: false,
            own_name: None,
        }
    }

    fn serving() -> AppServerView {
        AppServerView::Serving {
            url: "http://192.168.1.10:8081".into(),
            node_peer_id: "2KNodeSevenFullBase58Id".into(),
        }
    }

    /// **The order is the decision.** The URL needs nothing typed on the far
    /// end; the command needs a paste and a reload. An operator who reads only
    /// the first row must have read the better one, so this asserts position
    /// and not merely membership.
    #[test]
    fn the_url_comes_before_the_command_it_replaces() {
        let steps = connect_steps(&backend(), &serving());
        assert_eq!(steps.len(), 2);
        assert_eq!(
            steps[0],
            ConnectStep::OpenUrl {
                url: "http://192.168.1.10:8081".into(),
                provisioned: true,
            },
        );
        assert!(matches!(
            steps[1],
            ConnectStep::PasteCommand { scope: PairScope::Lan, .. }
        ));
    }

    /// Serving without a rendezvous still yields a URL — and one that must not
    /// claim to be the finished flow. The visitor gets a working app and no way
    /// to reach anybody, which is exactly what `provisioned: false` is for.
    ///
    /// There is no pairing line in this state either, and that is not an
    /// oversight: `pairing_commands` refuses to print a command for a node that
    /// is off, because it would tell someone to join something that will refuse
    /// them.
    #[test]
    fn serving_without_a_rendezvous_offers_the_url_unprovisioned_and_no_command() {
        let b = BackendStatusView { signaling_node: false, ..backend() };
        let s = AppServerView::ServingUnprovisioned { url: "http://192.168.1.10:8081".into() };
        let steps = connect_steps(&b, &s);
        assert_eq!(
            steps,
            vec![ConnectStep::OpenUrl {
                url: "http://192.168.1.10:8081".into(),
                provisioned: false,
            }],
        );
    }

    /// A rendezvous with no app server is the *other* half — the manual path,
    /// which is what you want against a desktop that is not handing out the app
    /// (or a device that is already running one).
    #[test]
    fn a_rendezvous_alone_offers_the_manual_path() {
        let steps = connect_steps(&backend(), &AppServerView::Off);
        assert_eq!(steps.len(), 1);
        assert!(matches!(
            steps[0],
            ConnectStep::PasteCommand { scope: PairScope::Lan, .. }
        ));
    }

    /// Both open doors produce both lines, still behind the URL. The internet
    /// line only ever appears when a mapping is live (`pairing_commands`), so
    /// this cannot advertise a door that is not there.
    #[test]
    fn an_open_router_adds_a_third_step_and_the_url_still_leads() {
        let b = BackendStatusView {
            external_addr: Some("ws://203.0.113.7:4041".into()),
            ..backend()
        };
        let steps = connect_steps(&b, &serving());
        assert_eq!(steps.len(), 3);
        assert!(matches!(steps[0], ConnectStep::OpenUrl { .. }));
        assert!(matches!(
            steps[1],
            ConnectStep::PasteCommand { scope: PairScope::Lan, .. }
        ));
        assert!(matches!(
            steps[2],
            ConnectStep::PasteCommand { scope: PairScope::Internet, .. }
        ));
    }

    /// Nothing served and nothing to join: no steps, so the renderer omits the
    /// card entirely. An empty "Connect another device" card is a question with
    /// no answer, and the remedy — the switches — is already on screen above it.
    #[test]
    fn nothing_running_yields_no_steps_at_all() {
        let off = BackendStatusView { signaling_node: false, ..backend() };
        assert!(connect_steps(&off, &AppServerView::Off).is_empty());
    }
}

#[cfg(test)]
mod pairing_tests {
    use super::*;

    fn backend() -> BackendStatusView {
        BackendStatusView {
            peer_id: "2KNodeSevenFullBase58Id".into(),
            short_id: "2KNodeSevenF".into(),
            status: "running".into(),
            ws_addr: Some("ws://192.168.1.10:4041".into()),
            signaling_node: true,
            external_addr: None,
            port_mapping: false,
            port_mapping_note: None,
            terminal: false,
            terminal_program: None,
            terminal_unavailable: false,
            own_name: None,
        }
    }

    /// The line must be exactly what the verb parses. Asserted as a whole
    /// string, not by `contains`: the argument ORDER is the part a reader cannot
    /// check and the part that silently produces `no connector with peer-id
    /// ws://…` on the other machine.
    #[test]
    fn the_lan_line_is_the_command_the_connector_verb_accepts() {
        let rows = pairing_commands(&backend());
        assert_eq!(rows.len(), 1, "no door is open, so there is one line");
        assert_eq!(rows[0].0, PairScope::Lan);
        assert_eq!(
            rows[0].1,
            "connector add 2KNodeSevenFullBase58Id ws://192.168.1.10:4041"
        );
    }

    /// A forwarded address is an ADDITIONAL line, and the LAN one stays — a
    /// mapped address is not guaranteed to hairpin back onto its own network,
    /// so replacing the LAN line would strand the machine in the next room.
    #[test]
    fn an_open_door_adds_a_second_line_and_does_not_replace_the_first() {
        let b = BackendStatusView {
            external_addr: Some("ws://203.0.113.7:4041".into()),
            ..backend()
        };
        let rows = pairing_commands(&b);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, PairScope::Lan);
        assert_eq!(rows[1].0, PairScope::Internet);
        assert!(rows[1].1.ends_with("ws://203.0.113.7:4041"), "{}", rows[1].1);

        // Same address twice is one line: two rows carrying an identical
        // command is not a choice, it is a rendering bug wearing one.
        let same = BackendStatusView {
            external_addr: Some("ws://192.168.1.10:4041".into()),
            ..backend()
        };
        assert_eq!(pairing_commands(&same).len(), 1);
    }

    /// Nothing to join, nothing to print. Both halves, because they fail
    /// differently: a stopped node refuses the caller, a stopped listener has no
    /// address to give — and either way an instruction that cannot work is worse
    /// than an absent row.
    #[test]
    fn a_node_that_is_off_or_not_listening_offers_no_pairing_line() {
        let off = BackendStatusView { signaling_node: false, ..backend() };
        assert!(pairing_commands(&off).is_empty(), "the rendezvous is off");

        let silent = BackendStatusView { ws_addr: None, ..backend() };
        assert!(pairing_commands(&silent).is_empty(), "nothing is listening");

        let blank = BackendStatusView { ws_addr: Some(String::new()), ..backend() };
        assert!(pairing_commands(&blank).is_empty(), "an empty address is not an address");
    }

    /// The distinction the whole three-state enum exists for: serving *with* a
    /// rendezvous is "type this URL and you are done"; serving *without* one
    /// hands over a working app that still cannot reach anybody. A two-state
    /// "on/off" would promise the first while delivering the second.
    #[test]
    fn serving_without_a_rendezvous_is_its_own_state_not_just_on() {
        assert_eq!(
            AppServerView::grade(true, Some("http://192.168.1.9:8081"), Some("2KaNODE"), None),
            AppServerView::Serving {
                url: "http://192.168.1.9:8081".into(),
                node_peer_id: "2KaNODE".into(),
            },
        );
        assert_eq!(
            AppServerView::grade(true, Some("http://192.168.1.9:8081"), None, None),
            AppServerView::ServingUnprovisioned { url: "http://192.168.1.9:8081".into() },
            "a visitor gets the app but must still add a connector by hand",
        );
        // An empty node-id is the same absence as a missing one — it arrives
        // over IPC, where "" and null are not reliably distinct.
        assert_eq!(
            AppServerView::grade(true, Some("http://x:8081"), Some(""), None),
            AppServerView::ServingUnprovisioned { url: "http://x:8081".into() },
        );
    }

    /// Serving with nothing to type is not a state the backend can produce (the
    /// URL is read back from the bound socket). If it ever were, the row must
    /// say Off rather than claim a service with no address — the same rule as
    /// the pairing row, which renders nothing when nothing is listening.
    #[test]
    fn serving_with_no_url_is_reported_as_off() {
        assert_eq!(AppServerView::grade(true, None, Some("2KaNODE"), None), AppServerView::Off);
        assert_eq!(AppServerView::grade(true, Some(""), Some("2KaNODE"), None), AppServerView::Off);
        assert_eq!(AppServerView::grade(false, Some("http://x:8081"), Some("n"), None), AppServerView::Off);
        assert!(!AppServerView::Off.is_serving());
        assert!(AppServerView::grade(true, Some("http://x:8081"), None, None).is_serving());
    }

    /// **"You switched this off" and "this could not start" are different
    /// facts**, and until 2026-09-07 they rendered identically — a failed bind
    /// produced a plain off switch, so the operator saw a service they had not
    /// disabled, with no reason and nothing to act on.
    ///
    /// The measured cost of the collapse: a leftover `make serve` held port
    /// 8081, the desktop silently moved to an ephemeral port, and the other
    /// device loaded a three-day-old build for two sessions. Nothing on either
    /// machine said the word "8081".
    #[test]
    fn a_server_that_could_not_start_is_not_reported_as_switched_off() {
        let v = AppServerView::grade(false, None, None, Some("Port 8081 is already in use"));
        assert_eq!(
            v,
            AppServerView::Failed { detail: "Port 8081 is already in use".into() },
            "a failed bind must not be indistinguishable from an off switch",
        );
        assert!(!v.is_serving(), "it is still not serving");
        assert!(v.url().is_none(), "and there is nothing to type");
    }

    /// The detail must survive into the row verbatim. A generic localized
    /// "could not start" would drop the port number, which is the only part of
    /// the message a reader can act on.
    #[test]
    fn the_failure_detail_reaches_the_row_and_names_the_port() {
        let AppServerView::Failed { detail } =
            AppServerView::grade(false, None, None, Some("Port 8081 is already in use"))
        else {
            panic!("expected Failed");
        };
        assert!(detail.contains("8081"), "the port must survive grading: {detail}");
    }

    /// A recovered retry must not leave the row stuck on a fault that is over —
    /// so a bound socket outranks a recorded error. The backend clears it too;
    /// this pins the classifier so both halves have to fail for the row to lie.
    #[test]
    fn a_live_socket_outranks_a_stale_recorded_failure() {
        assert_eq!(
            AppServerView::grade(true, Some("http://x:8081"), Some("2KaNODE"), Some("old error")),
            AppServerView::Serving {
                url: "http://x:8081".into(),
                node_peer_id: "2KaNODE".into(),
            },
        );
    }

    /// An empty string is not a reason. It arrives over IPC where "" and null
    /// are not reliably distinct, and rendering an empty Failed row would be a
    /// service reporting a fault it cannot name.
    #[test]
    fn an_empty_error_is_the_same_absence_as_no_error() {
        assert_eq!(AppServerView::grade(false, None, None, Some("")), AppServerView::Off);
    }
}

/// ⭐ **What a peer is, to the person looking** (`B-422`, *My Peers*): read from what it serves, never
/// guessed from an address or this window's OS. `NotKnown` until it has been asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PeerKind {
    /// A program on a machine: it serves a `host/` handler, or it is the native peer this desktop runs.
    Computer,
    /// A browser tab: it serves none.
    Browser,
    /// Not asked yet, or it did not say.
    NotKnown,
}

/// What this window's peer may do on that peer, as far as this peer knows (`B-422`'s first cut is
/// local: what WE hold, never what others hold on each other).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MyAccess {
    /// We read its settings record, which only its manager grant (or full access) covers.
    Manage,
    /// Connected and holding no more than what it shares with us.
    SharesOnly,
    /// Not connected now and not managed: nothing to say about it.
    None,
}

/// One card in *My Peers*.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerCard {
    pub peer_id: String,
    pub name: String,
    pub kind: PeerKind,
    /// The kernel's liveness, in the one vocabulary every window renders.
    pub link: crate::adapters::connectivity::peer_liveness::ConnDisplay,
    /// What it serves, as i18n keys (`mypeers.serves_*`), in a fixed order. Empty until asked.
    pub serves: Vec<&'static str>,
    pub access: MyAccess,
    /// The native peer this desktop app runs.
    pub this_desktop: bool,
    /// The card whose management panel the window shows below.
    pub selected: bool,
    /// You gave it a name (Connections' name record): someone you know, drawn even when not connected.
    pub named: bool,
    /// Whose name [`Self::name`] is, when it is not yours: a registry's (and which) or the peer's own claim
    /// (`views::name_note`, `B-441`). Shown under the name in the picked peer's panel.
    pub name_note: Option<String>,
    /// The computers you manage on which it has a session live now, by that computer's own record
    /// (`BackendAuthObservation.rows`): how it is connected when it is not connected to you.
    pub via: Vec<String>,
    /// A computer you manage on which it has a session at all, live or not: where full access is given.
    pub on_host: Option<String>,
    /// That computer says it holds full access (its markers).
    pub full_access_held: bool,
    /// The map drew it earlier in this window's life: drawn still, faded, where it was, after it drops.
    pub kept: bool,
}

/// ⭐ **What can be done to the picked peer** (`DESIGN-2026-12-21-b` §3): the SAME operations Connections'
/// rows ran (`Action::ReachPeer`, `ConnectionsWriter::set_name`, `Action::ForgetConnection`,
/// `set_full_access`, and *Share…* = a share is made on a folder, in Files). Its forms open in the panel.
#[derive(Clone, Debug)]
pub struct PickedActs {
    pub peer_id: String,
    /// This window's peer: what *Reconnect* dials from.
    pub local: String,
    pub reach: crate::shell::views::peer_connections::output::RowReach,
    pub last_attempt: Option<crate::adapters::connectivity::reachability::LastAttempt>,
    pub connected: bool,
    /// `"{host}\x1f{peer}"` when a computer you manage holds a session for it, and whether it holds full access.
    pub full_access: Option<(String, bool)>,
    /// The desktop's own computer: not forgotten from here.
    pub this_desktop: bool,
    pub name_form: Option<crate::shell::views::peer_connections::output::NameForm>,
    pub forget_ask: Option<crate::shell::views::peer_connections::output::ForgetAsk>,
    pub share_next: Option<crate::shell::views::peer_connections::output::ShareNext>,
    /// What the last full-access press did, and whether it failed.
    pub notice: Option<(String, bool)>,
}

/// ⭐⭐ **The map** (`DESIGN-2026-12-21-b` §2): *You → your computers → who is on them*, left to right.
/// Pure data with its geometry decided ([`super::model::peer_map`]), so the renderer only draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeerMap {
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    /// The drawing's height in viewBox units.
    pub height: f32,
    /// The drawing's width in viewBox units: [`MAP_WIDTH`], or [`TREE_WIDTH`] for the tree.
    pub width: f32,
    /// Laid out as an indented tree ([`super::model::tree_layout`]): a link is an elbow from the shallower
    /// node down to the deeper one.
    pub tree: bool,
}

/// The map's width in viewBox units; it scales to the window.
pub const MAP_WIDTH: f32 = 640.0;
/// How far a tree level is indented, in viewBox units.
pub const TREE_INDENT: f32 = 24.0;
/// The tree's width: three levels and a margin each side. Narrow on purpose, so it is drawn large.
pub const TREE_WIDTH: f32 = 10.0 + 2.0 * TREE_INDENT + NODE_W + 10.0;
/// One node's box.
pub const NODE_W: f32 = 180.0;
pub const NODE_H: f32 = 34.0;

/// What a node is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// This page's own peer.
    You,
    Computer,
    Browser,
    NotKnown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapNode {
    /// The peer id; for *You*, this page's system peer id (what picking it sends).
    pub id: String,
    /// The computer it is drawn under (column 2), live or dropped: where the tree puts it.
    pub parent: Option<String>,
    pub name: String,
    pub kind: NodeKind,
    pub link: crate::adapters::connectivity::peer_liveness::ConnDisplay,
    /// You manage it (its settings are yours to change).
    pub manage: bool,
    pub selected: bool,
    /// Top-left corner, in viewBox units.
    pub x: f32,
    pub y: f32,
}

/// A link that exists, from a record we hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapEdge {
    pub from: String,
    pub to: String,
    /// Up now (solid) or being dialed (dashed).
    pub up: bool,
}

/// One line of *Seen before*: a peer this app has a record of that is not live, not named, not managed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenRow {
    pub peer_id: String,
    pub name: String,
}
