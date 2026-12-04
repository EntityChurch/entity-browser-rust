//! WebRTC provisioning — which signaling node the §6.5 establisher
//! rendezvouses through, and the parsers that read it from a build knob or a
//! query. Pure values and parsers: moved out of `session_config` (the shell)
//! so the connectivity adapters can name them (`PLAN-2026-11-20-a` P4).

/// v11 WebRTC provisioning — the app-side **native shadow** of the worker
/// protocol's `WireWebRtcConfig`, which is `#![cfg(target_arch = "wasm32")]`
/// and so cannot be named in this natively-compiled module. `app.rs` converts
/// this to the wire type at the `InitParams` boundary (the same "decoupled
/// serializable shadow, convert at the boundary" split the wire type itself
/// documents). This is the *capability* — which signaling node the §6.5
/// establisher rendezvouses through — and is deployment-wide. **Which peers
/// install an establisher is still narrower than "everyone":** only the primary
/// does ([`webrtc_install_primary`]), and an additional peer must ask
/// explicitly. That is the part of the v6 Subscribe lesson that survives — a
/// worker-wide "config present" must not silently enable *every* peer. Whether
/// the primary installs, on the other hand, follows directly from this being
/// present; see [`webrtc_install_primary`] for why that axis collapsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRtcProvisioning {
    /// The signaling node's peer-id. Required alongside `node_addr` — the
    /// carrier authenticates the node, so an address without its id is an
    /// unauthenticated rendezvous (rust's provisioning-payload ruling).
    pub node_peer_id: String,
    /// The node's browser-reachable address (`ws://` / `wss://`). A browser
    /// cannot open a raw TCP socket, so a TCP-only node is unreachable here.
    pub node_addr: String,
    /// ICE servers for the browser's own ICE agent. **Empty is legal and means
    /// host-candidates-only** — a LAN-only deployment (rung-1) — never "use a
    /// public default", which would enrol a third party invisibly. Carried so
    /// the harness / a real-NAT (rung-2) deployment can populate it; the
    /// build-knob default leaves it empty.
    pub ice_servers: Vec<IceServer>,
    /// §6.5 negotiation tunables. `None` = the worker impl's defaults.
    pub poll_interval_ms: Option<u64>,
    pub max_deadline_ms: Option<u64>,
}

impl WebRtcProvisioning {
    /// Append a parsed relay to [`Self::ice_servers`].
    ///
    /// Additive rather than a fourth argument to [`resolve_webrtc_provisioning`]
    /// because only the connector-registry path has a relay to supply: the URL
    /// query and the build knob carry reflectors only, and widening the shared
    /// signature would make every caller state a `None` it has no opinion about.
    ///
    /// **A second `IceServer`, never merged into the first.** An `RTCIceServer`
    /// carries one credential pair for all its URLs, so folding a credentialed
    /// relay in beside credential-free reflectors would either attach the
    /// username to the reflectors (which §9.3 forbids them to have) or drop it
    /// from the relay (which gathers no relay candidates). Two entries is what
    /// the browser API means.
    pub fn with_relay(mut self, relay: Option<IceServer>) -> Self {
        if let Some(r) = relay {
            self.ice_servers.push(r);
        }
        self
    }

    /// Is a **reflector** provisioned — as opposed to *any* ICE server?
    ///
    /// **The distinction only came into existence when the relay field landed,
    /// and reading `!ice_servers.is_empty()` for it is now wrong.** That list is
    /// mixed: a relay-only session has one entry and no reflector at all. The
    /// consumer is [`crate::adapters::connectivity::reachability`], where this single bool is the whole
    /// difference between *"we asked a reflector and learned nothing"* and *"we
    /// never asked"* — so conflating the two tells a user with a rented relay
    /// and no reflector that **their reflector did not answer**, sending them to
    /// fix something they never configured. That is the cry-wolf failure the
    /// classifier exists to prevent, arriving through the back door.
    pub fn has_reflector(&self) -> bool {
        self.ice_servers.iter().any(|s| !s.is_relay())
    }

    /// Is a **relay** provisioned? Not yet an input to the classifier — see the
    /// `RelayUnreachable` gap in `BUILDOUT-SIGNALING-AND-NETWORK-EXTENSIONS.md`
    /// §8C item 27 — but it is the other half of [`Self::has_reflector`] and the
    /// two must be read off the same discriminator.
    ///
    /// Deliberately built and left unwired: shipping it with `has_reflector`
    /// keeps the pair symmetric and means the `RelayUnreachable` arm is a
    /// classifier change alone. Allowed rather than deleted per the standing
    /// rule on no-caller surfaces.
    #[allow(dead_code)]
    pub fn has_relay(&self) -> bool {
        self.ice_servers.iter().any(|s| s.is_relay())
    }
}

/// One ICE server for the browser's ICE agent (native shadow of the protocol's
/// `WireIceServer`). A `stun:` entry carries no credentials; a `turn:`/`turns:`
/// entry carries both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IceServer {
    pub urls: Vec<String>,
    pub username: Option<String>,
    pub credential: Option<String>,
}

impl IceServer {
    /// **An entry is a relay iff it carries credentials.** The one discriminator
    /// — `parse_relay` enforces it on the way in (both halves or a refusal),
    /// `connectors::pack_mirror` partitions the localStorage mirror on it, and
    /// [`WebRtcProvisioning::has_reflector`] reads it back out. Three call sites
    /// that must agree, so they ask the same function rather than each spelling
    /// the predicate: the mirror already ate a relay once by disagreeing with
    /// the parser about what a relay looks like.
    ///
    /// Deliberately `||` rather than `&&`: a half-credentialed entry cannot be
    /// built through `parse_relay`, and if one ever appears it is a relay we
    /// should not mistake for a reflector.
    pub fn is_relay(&self) -> bool {
        self.username.is_some() || self.credential.is_some()
    }
}

/// Parse a user-supplied reflector list into [`IceServer`] entries.
///
/// Accepts comma- and/or whitespace-separated URLs and returns them as **one**
/// `IceServer` carrying every URL — which is what an `RTCIceServer` with no
/// credentials is, and matches `EXTENSION-SIGNALING` §9.3 forbidding reflector
/// authentication: no credential, nothing to expire, nothing to rotate.
///
/// **`turn:`/`turns:` is refused here and belongs in the relay field** — which
/// exists (see [`parse_relay`] directly below, and the three boxes on the
/// connector row). Accepting one *here* would build an `RTCIceServer` with no
/// credentials that silently gathers no relay candidates — a reflector that
/// looks configured and does nothing, the failure mode this whole area keeps
/// producing — so `validate_reflector_uri` refuses it **by pointing at the
/// right field**, not by saying the product cannot do it.
///
/// This paragraph used to end *"carrying credentials is a later, additive
/// shape"*. That shape landed. **A concession's expiry is worth writing down
/// where the concession is made, and then the note has to be spent** — a
/// comment describing a limitation the code no longer has reads as a product
/// statement, and this one had already been copied into the release notes as
/// one.
///
/// An empty/blank input is `Ok(vec![])`, not an error: **host-candidates-only is
/// a legal deployment** (a LAN, our own green gates), never "use a public
/// default", which would enrol a third party invisibly.
///
/// The refusal strings are `i18n-ignore`d, matching the rest of this validation
/// family (`connectors::validate_node_peer_id`, `connectors::add_connector`),
/// which is English throughout. Extract the family together or not at all — a
/// window where two of five refusals are translated reads as a bug.
pub fn parse_ice_urls(raw: &str) -> Result<Vec<IceServer>, String> {
    let urls: Vec<String> = raw
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    for u in &urls {
        validate_reflector_uri(u)?;
    }
    Ok(vec![IceServer { urls, username: None, credential: None }])
}

/// Parse a user-supplied **relay** (TURN) list plus its credentials into an
/// [`IceServer`], or `Ok(None)` when no relay is configured.
///
/// # Why this is a separate field from the reflectors, and not one list
///
/// A reflector and a relay are different kinds of thing and the split is not
/// cosmetic. A reflector is a commodity — credential-free by spec
/// (`EXTENSION-SIGNALING` §9.3 forbids reflector authentication: no credential,
/// nothing to expire, nothing to rotate), and **node-advertisable**, which is
/// why `Connector::ice_advertised` exists and why its dedup is defined over
/// published bytes exactly. A relay is rented, carries credentials, forwards
/// every packet, and `EXTENSION-REGISTRY` §3b deliberately has **no credential
/// channel** — a node cannot advertise one. Merging them into one field would
/// put a credentialed entry into the list §4.5.1 merges byte-for-byte.
///
/// # The refusal that is the whole point
///
/// A relay URL **without** both a username and a credential is refused. It is
/// not a harmless partial config: `RTCPeerConnection` accepts it, the entry
/// looks configured in every surface, and it gathers **no relay candidates at
/// all**. That is the exact failure mode this area keeps producing — something
/// that looks set up and silently does nothing — and it is worse than an empty
/// field, because an empty field is at least legible. Refuse it where the user
/// typed it, and say which half is missing.
///
/// A `stun:` URI here is refused too, pointing back at the reflector field: the
/// two lists have different credential semantics, and a reflector smuggled in
/// here would be handed a username it must not have.
///
/// # Where the credential lives
///
/// In the connector row, in this peer's own tree, in plaintext — the same place
/// and the same protection as the rest of the app's configuration. Worth stating
/// rather than implying: a TURN credential is usually a shared, rotatable
/// secret, and this is not a secret store.
pub fn parse_relay(
    raw_urls: &str,
    username: &str,
    credential: &str,
) -> Result<Option<IceServer>, String> {
    let urls: Vec<String> = raw_urls
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let (user, cred) = (username.trim(), credential.trim());

    if urls.is_empty() {
        // No relay is the norm and is not an error — but credentials with no
        // URL to attach them to is a half-filled form, and saying so beats
        // discarding what was typed.
        if !user.is_empty() || !cred.is_empty() {
            return Err(
                "a relay username/credential needs a relay URL — \
                 add one like turn:relay.example.org:3478" // i18n-ignore
                    .to_string(),
            );
        }
        return Ok(None);
    }

    for u in &urls {
        let scheme = u.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
        match scheme.as_deref() {
            Some("turn") | Some("turns") => {
                if u.contains("//") {
                    return Err(format!(
                        "'{u}' is not a TURN URI — RFC 7065 is turn:host[:port], with no '//'" // i18n-ignore
                    ));
                }
                if u.split_once(':').map(|(_, r)| r.trim().is_empty()).unwrap_or(true) {
                    return Err(format!("'{u}' names no host")); // i18n-ignore
                }
            }
            Some("stun") | Some("stuns") => {
                return Err(format!(
                    "'{u}' is a reflector (STUN) — put it in the Reflectors field. \
                     A reflector takes no credentials" // i18n-ignore
                ));
            }
            _ => {
                return Err(format!(
                    "'{u}' is not a relay URI — expected turn:host[:port]" // i18n-ignore
                ))
            }
        }
    }

    // Name the missing half specifically. "Invalid relay" would send the user
    // looking at the URL they got right.
    match (user.is_empty(), cred.is_empty()) {
        (true, true) => Err(
            "a relay needs a username and a credential — without them it gathers \
             no relay candidates while looking configured" // i18n-ignore
                .to_string(),
        ),
        (true, false) => Err("a relay needs a username as well as a credential".to_string()), // i18n-ignore
        (false, true) => Err("a relay needs a credential as well as a username".to_string()), // i18n-ignore
        (false, false) => Ok(Some(IceServer {
            urls,
            username: Some(user.to_string()),
            credential: Some(cred.to_string()),
        })),
    }
}

/// Validate ONE reflector URI against `EXTENSION-SIGNALING` §4.5.1 /
/// `EXTENSION-REGISTRY` §3b.0 — the RFC 7064 form, which both fields pin
/// identically and which MUST NOT differ in shape between them.
///
/// **Split out from [`parse_ice_urls`] because the two callers need different
/// failure granularity, and that difference is deliberate.** A *typed* list is
/// all-or-nothing: it is refused whole at `connectors::add_connector` so the
/// user fixes their typo. A *node-advertised* list is merged per entry — one
/// malformed entry from a remote node must not discard the reflectors the user
/// configured themselves, because the node is not the user's to correct.
///
/// Never repairs. §4.5.1 pins the published form precisely so that no consumer
/// runs a transform: given `1.2.3.4:3478` one consumer prepends `stun:` and
/// another does not, and a prepending consumer handed `stun:1.2.3.4:3478`
/// produces `stun:stun:…`. A browser hands these to `RTCIceServer.urls`
/// verbatim, where a malformed entry **throws at `RTCPeerConnection`
/// construction** rather than degrading to host-only.
pub fn validate_reflector_uri(u: &str) -> Result<(), String> {
    let scheme = u.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    match scheme.as_deref() {
        // RFC 7064: `stun:host[:port]` — non-hierarchical, so there is no
        // `//` and a `stun://…` is a typo worth catching here.
        Some("stun") | Some("stuns") => {
            if u.contains("//") {
                return Err(format!(
                    "'{u}' is not a STUN URI — RFC 7064 is stun:host[:port], with no '//'" // i18n-ignore
                ));
            }
            if u.split_once(':').map(|(_, rest)| rest.trim().is_empty()).unwrap_or(true) {
                return Err(format!("'{u}' names no host")); // i18n-ignore
            }
            Ok(())
        }
        Some("turn") | Some("turns") => Err(format!(
            "'{u}' is a relay (TURN), which needs a username and credential — \
             put it in the Relay field, not here" // i18n-ignore
        )),
        _ => Err(format!(
            "'{u}' is not a reflector URI — expected stun:host[:port]" // i18n-ignore
        )),
    }
}

/// Resolve WebRTC provisioning from a `(node_peer_id, node_addr)` pair, plus the
/// node's optional reflectors. **Both halves of the node are required** — a lone
/// address is an unauthenticated rendezvous and a lone peer-id has nowhere to
/// dial — so any missing/blank half yields `None` (fails closed, D3).
///
/// **`ice` is optional and degrades LOUDLY, never silently.** A malformed list
/// is warned about and dropped rather than failing the whole node: rendezvous
/// (meet, discovery) rides the node and works fine on host candidates, so a typo
/// in a reflector must not cost the user their signaling. The place a bad value
/// is *refused* is where it is typed — `connectors::add_connector` — so this
/// path only ever sees a legacy row, a URL param, or a build knob.
///
/// Pure and native-testable; the three provisioning sources (build knob, URL
/// query, durable connector registry) all funnel through here, which is what
/// keeps them from disagreeing about what a provisioned session speaks.
pub fn resolve_webrtc_provisioning(
    node_peer_id: Option<&str>,
    node_addr: Option<&str>,
    ice: Option<&str>,
) -> Option<WebRtcProvisioning> {
    let clean = |o: Option<&str>| o.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let ice_servers = match ice.map(parse_ice_urls).transpose() {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => {
            tracing::warn!(
                error = %e,
                "webrtc provisioning: ignoring a malformed reflector list — this session \
                 will gather HOST CANDIDATES ONLY and will not traverse a NAT"
            );
            Vec::new()
        }
    };
    match (clean(node_peer_id), clean(node_addr)) {
        (Some(node_peer_id), Some(node_addr)) => Some(WebRtcProvisioning {
            node_peer_id,
            node_addr,
            ice_servers,
            poll_interval_ms: None,
            max_deadline_ms: None,
        }),
        _ => None,
    }
}

/// The build-time WebRTC provisioning *capability* — the §6.5 signaling node,
/// from `ENTITY_WEBRTC_NODE_PEER` + `ENTITY_WEBRTC_NODE_ADDR` (both required,
/// [`resolve_webrtc_provisioning`]). `None` on a default build → no establisher
/// is provisioned on any worker (exact v10 behaviour). This is the **build-knob
/// layer** — available *before* the boot worker spawns (`InitParams.webrtc` is
/// Init-only upstream, so a post-boot deployment-config fetch cannot reach it),
/// and per this module's convention (see [`crate::shell::session_config::boot_default`]) the build knob is
/// the **testing / dev** path. The production per-domain mechanism is
/// `/entity-deployment.json`; carrying the node there is a later, additive
/// layer (it needs a pre-spawn fetch) and is deliberately not wired yet.
pub fn webrtc_provisioning_default() -> Option<WebRtcProvisioning> {
    resolve_webrtc_provisioning(
        option_env!("ENTITY_WEBRTC_NODE_PEER"),
        option_env!("ENTITY_WEBRTC_NODE_ADDR"),
        option_env!("ENTITY_WEBRTC_ICE"),
    )
}

/// Whether the **primary** peer installs the §6.5 establisher.
///
/// **A provisioned signaling node *is* the decision.** `provisioned` is whether
/// [`crate::adapters::connectivity::connectors::resolve_provisioning`] yielded a node at all —
/// URL param, the user's durable connector selection, or the build knob.
///
/// This used to be a second, independent axis (`ENTITY_WEBRTC_ENABLE_PRIMARY`
/// / `?webrtc_enable=1`) that had to be set *as well*, on the v6 reasoning that
/// "a worker-wide config present must not silently enable every peer". That
/// reasoning was about a **deployment-wide build knob**, and it stopped
/// describing reality when the connector registry landed: choosing a connector
/// in the UI is a user *act*, and there was never a surface to perform the
/// second half. The result was that every build a user actually runs resolved a
/// node and then installed nothing — the registry and the naming modes both
/// reached a connect that could not happen.
///
/// So the axes collapse. What survives from v6 is the part that was really
/// load-bearing: **fail closed** — no node, no establisher, in every branch,
/// because the worker-host *rejects* an Init that enables with no config.
///
/// `url_override` is [`webrtc_enable_from_query`]: `Some(false)` is an explicit
/// kill switch (a debugging affordance, and the one way to boot a provisioned
/// deployment with the seam off); `Some(true)` cannot conjure a node it does not
/// have; `None` — the normal case — follows the provisioning.
pub fn webrtc_install_primary(provisioned: bool, url_override: Option<bool>) -> bool {
    provisioned && url_override.unwrap_or(true)
}

/// Extract a URL query-param value from a raw `location.search` string
/// (`"?a=1&b=2"` or `"a=1&b=2"`). Returns the first match's raw value. No
/// percent-decoding — callers use it for `ws://host:port` values, whose chars
/// (`:` `/`) are query-legal unencoded; a value containing `&`/`=`/`#` is not
/// supported here (none of ours do). Mirrors the `main.rs` `?worker=` idiom.
/// One query parameter, **percent-decoded**.
///
/// The decode is not optional and its absence was a live bug: the desktop's SPA
/// server redirects a bare `/` to `?webrtc_node=ws%3A%2F%2F…` (a `ws://` URL
/// must be encoded or a parser truncates it at the first `:`), and reading it
/// raw handed the establisher the literal string `ws%3A%2F%2F192.168.68.55%3A4041`
/// as a node address. Nothing downstream validates the scheme at runtime — only
/// `build.rs` does — so it **installed cleanly**, and `net` then reported
/// `OK rendezvous … at ws%3A%2F%2F…`: a green row containing an address no
/// socket could ever open. Measured in a real browser against a real desktop.
///
/// `+` is deliberately **not** treated as a space: this is a URL query, not an
/// `application/x-www-form-urlencoded` form body, and a `+` in a peer-id or an
/// address is a literal.
fn query_param<'a>(query: &'a str, key: &str) -> Option<std::borrow::Cow<'a, str>> {
    let raw = query.trim_start_matches('?').split('&').find_map(|pair| {
        let mut parts = pair.splitn(2, '=');
        (parts.next() == Some(key)).then(|| parts.next().unwrap_or(""))
    })?;
    Some(percent_decode(raw))
}

/// Decode `%XX` escapes. Borrows when there is nothing to decode, which is the
/// common case (a Base58 peer-id needs no escaping).
///
/// **The mechanism lives in [`crate::base::percent`]; the policy lives here.** A
/// malformed escape yields the original rather than an error: this feeds a
/// fail-closed resolver, and handing it undecodable bytes is a better outcome
/// than a panic on a URL somebody typed. The reference parser
/// ([`crate::base::entity_ref`]) takes the opposite policy over the same decoder,
/// because `REF-R20` owes a refusal where this owes a best effort.
pub(crate) fn percent_decode(s: &str) -> std::borrow::Cow<'_, str> {
    crate::base::percent::decode_lenient(s)
}

/// Runtime WebRTC provisioning from a URL query — the dev/showcase / e2e
/// injection channel, **higher precedence than the build knob** and never
/// persisted (`deployment_config.rs` precedence). Reads `webrtc_node_peer` +
/// `webrtc_node`; both required (via [`resolve_webrtc_provisioning`]). Its
/// reason for existing: a per-test signaling node has a **dynamic** address the
/// compile-time knob cannot carry.
pub fn webrtc_provisioning_from_query(query: &str) -> Option<WebRtcProvisioning> {
    // Bound before the call: each `Cow` must outlive the `&str` handed on.
    let node_peer = query_param(query, "webrtc_node_peer");
    let node_addr = query_param(query, "webrtc_node");
    // `?webrtc_ice=stun:host:3478` — the rung-2 harness channel, same reason
    // the node halves are here: a per-test reflector has an address the
    // compile-time knob cannot carry.
    let ice = query_param(query, "webrtc_ice");
    resolve_webrtc_provisioning(
        node_peer.as_deref(),
        node_addr.as_deref(),
        ice.as_deref(),
    )
}

/// The primary-install *override* from a URL query (`?webrtc_enable=1`|`true`,
/// or bare `?webrtc_enable`; `=0`/`=no`/`=false` to refuse). `None` = not named,
/// which is the normal case and means "follow the provisioning"
/// ([`webrtc_install_primary`]).
///
/// It is no longer a required second half — see [`webrtc_install_primary`] for
/// why that axis collapsed. It remains as an explicit **off** switch, which is
/// worth keeping: it is how you boot a provisioned deployment with the seam
/// disabled to isolate whether a failure is WebRTC's.
pub fn webrtc_enable_from_query(query: &str) -> Option<bool> {
    query_param(query, "webrtc_enable").map(|v| {
        let v = v.trim();
        v.is_empty() || v == "1" || v.eq_ignore_ascii_case("true")
    })
}

/// The install shortfall (v12) — peer-ids we asked to `webrtc_enabled` that the
/// worker's `WireCaps.webrtc_peers` report says did NOT get a §6.5 establisher.
/// Empty = every enabled peer installed one. The worker-host refuses Init rather
/// than installing nothing, so today this is always empty — computing it anyway
/// is what keeps "the establisher installed" a **verified** property rather than
/// a remembered one (D13; the report is per-peer precisely so it can be diffed
/// against the per-peer request — never collapsed to one worker-wide bool).
pub fn webrtc_install_shortfall(requested: &[String], installed: &[String]) -> Vec<String> {
    requested
        .iter()
        .filter(|p| !installed.iter().any(|i| i == *p))
        .cloned()
        .collect()
}

/// The raw `location.search` (`"?a=1&b=2"`), or `""`. The pre-spawn-readable
/// dev/showcase provisioning channel (the e2e's dynamic signaling-node address
/// arrives here — the compile-time knob can't carry a per-test port).
#[cfg(target_arch = "wasm32")]
pub fn webrtc_url_query() -> String {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default()
}
