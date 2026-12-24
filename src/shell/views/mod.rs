//! Window view implementations.

pub mod access_log;
pub mod chain_trace;
pub mod chat;
pub mod content_site;
pub mod content_stream;
pub mod entity_tree;
pub mod path_tap;
pub mod feed;
pub mod event_log;
pub mod execute_console;
pub mod file_transfer;
pub mod games;
pub mod guide;
pub mod keybinds;
pub mod key_manager;
pub mod files;
pub mod knowledge_base;
pub mod peer_connections;
pub mod peer_management;
pub mod programs;
pub mod query_console;
pub mod registry_browser;
pub mod settings;
pub mod sharing;
pub mod shell;
pub mod site_editor;
pub mod storage;
pub mod system_monitor;
pub mod system_overview;
pub mod builds;
pub mod repos;
pub mod terminal;
pub mod notifications;
pub mod paging;
pub mod theme_editor;
pub mod wire_recorder;

pub use crate::base::ids::short_pid;

/// A Unix-ms timestamp as `YYYY-MM-DD` (UTC).
///
/// Exists for `GUIDE-SERVING-MODE` §8's third state, which is
/// *"Verified as of {published_at}"* — **with the date, always**. Bare
/// *"Verified"* is read by every user as *"this is current"*, which is the one
/// claim a signed root cannot support: a publisher who has not republished and
/// an origin withholding a newer root are byte-identical at our end. The date is
/// what lets a person notice a stale site, and against a withholding origin it is
/// the only detection mechanism that exists.
///
/// **Day resolution, deliberately, and UTC.** `published_at` is a property of the
/// *artifact*, not of our fetch, so minute precision would imply a freshness we
/// cannot offer — the same trap §8 names when it forbids *"last checked N minutes
/// ago"*. Local-time conversion is not attempted: the timestamp is the
/// publisher's, and shifting it into the reader's zone invents precision about
/// someone else's clock.
///
/// Dependency-free (Howard Hinnant's `civil_from_days`) rather than pulling a
/// date crate into the wasm bundle for one label.
pub fn format_day(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    // Shift the era so March is month 1 and the leap day lands at the end.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11], March-based
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// ⭐ **Which kind of name a label is** (`B-441`; core `PROPOSAL-POST-0.8.5-A` §1 and REGISTRY's ranking
/// draft: a view MUST tell them apart, and a peer's own claim never looks like either of the others).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameKind {
    /// The person's own name for the peer (Connections' name record, or this device's label for a peer it
    /// hosts). Shown alone.
    Yours,
    /// The name a registry this page trusts binds to the peer, and the origin of that registry. `name ✓`.
    Registry { issuer: String },
    /// The name the peer gives itself, read from it (`system/peer/self/alias`). `name · 2KLvT…`.
    OwnClaim,
    /// Nothing names it: the short key.
    Key,
}

/// A peer's label and the kind of name it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerLabel {
    pub text: String,
    pub kind: NameKind,
}

/// ⭐ **The display order, first that exists** (`REFERENCE-CONNECTIONS-UI` §2; arch `-22-g` A-22g-3): the
/// person's own name → a trusted registry's name, with its issuer → the name the peer gives itself, marked
/// as its claim → the short key. Never a full key. A registry's name outranks the peer's own: anyone can
/// call itself anything, including a name the registry vouches for on another peer.
pub fn label_of(yours: Option<String>, registry: Option<(String, String)>, own: Option<String>, pid: &str) -> PeerLabel {
    let given = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(n) = given(yours) {
        return PeerLabel { text: n, kind: NameKind::Yours };
    }
    if let Some((n, issuer)) = registry.and_then(|(n, i)| given(Some(n)).map(|n| (n, i))) {
        return PeerLabel { text: registry_named(&n), kind: NameKind::Registry { issuer } };
    }
    if let Some(n) = given(own) {
        return PeerLabel { text: self_named(&n, pid), kind: NameKind::OwnClaim };
    }
    PeerLabel { text: short_pid(pid), kind: NameKind::Key }
}

/// [`label_of`] over this page's reads: Connections' name record, else this device's label for a peer it
/// hosts; the pinned registry's name (a publisher known only from the deployment, `B-450`); the peer's own
/// alias for itself, read from it (`self_names`).
pub fn peer_label(peers: &crate::adapters::entity::peers::Peers, pid: &str) -> PeerLabel {
    let given = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
    let yours = given(crate::adapters::connectivity::connections::read_name(peers, pid))
        .or_else(|| given(peers.peer_metadata(pid).and_then(|m| m.label)));
    let registry = crate::shell::registry_names::registry_name_of(peers, pid).map(|n| {
        let issuer = crate::shell::session_config::pinned_registry().map(|(p, _)| p.origin).unwrap_or_default();
        (n, issuer)
    });
    let own = crate::adapters::connectivity::self_names::self_name_of(peers, pid);
    label_of(yours, registry, own, pid)
}

/// User-facing peer identity: [`peer_label`]'s text.
///
/// ⛔ The person's name comes first, and that order is the reference's: a
/// remote peer with metadata (the desktop's B) and a name read as its metadata
/// label everywhere but Connections, which said the name, until 11-30 (h).
pub fn display_name(peers: &crate::adapters::entity::peers::Peers, pid: &str) -> String {
    peer_label(peers, pid).text
}

/// The line a panel shows under a label that is not the person's own: whose name it is. `None` for the
/// person's own name and for a bare key.
pub fn name_note(kind: &NameKind) -> Option<String> {
    match kind {
        NameKind::Registry { issuer } => {
            let at = issuer.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
            Some(crate::i18n::t("peername.from_registry", &[("registry", if at.is_empty() { "?" } else { at })]))
        }
        NameKind::OwnClaim => Some(crate::i18n::t("peername.own_claim", &[])),
        NameKind::Yours | NameKind::Key => None,
    }
}

/// ⭐ **A name a trusted registry binds to the peer**: `entitychurch.org ✓`. Never with the key beside it,
/// so it never reads like the peer's own claim ([`self_named`]).
pub fn registry_named(name: &str) -> String {
    format!("{name} ✓")
}

/// ⭐ **The name a peer gives itself, with its key beside it** (`B-441`; core `-A` §1, and the operator,
/// 12-21 (q): *"a hybrid key/name form … while we see what works"*): `laptop · 2KLvT…`. The person's own
/// name for a peer is shown alone and a registry's with ✓, so the three never read alike.
pub fn self_named(name: &str, pid: &str) -> String {
    format!("{name} · {}…", pid.chars().take(5).collect::<String>())
}

#[cfg(test)]
mod name_tests {
    use super::*;

    const X: &str = "2KLvTq9XyZ";

    fn reg() -> Option<(String, String)> {
        Some(("entitychurch.org".into(), "https://entitychurch.org".into()))
    }

    #[test]
    fn the_order_is_yours_then_a_registrys_then_its_own_then_the_key() {
        let mine = Some("Ana".to_string());
        let own = Some("laptop".to_string());
        assert_eq!(label_of(mine, reg(), own.clone(), X).kind, NameKind::Yours, "REG-S3: yours first");
        let r = label_of(None, reg(), own.clone(), X);
        assert_eq!(r.text, "entitychurch.org ✓");
        assert_eq!(r.kind, NameKind::Registry { issuer: "https://entitychurch.org".into() });
        let o = label_of(None, None, own, X);
        assert_eq!((o.text.as_str(), o.kind), ("laptop · 2KLvT…", NameKind::OwnClaim));
        assert_eq!(label_of(Some("  ".into()), None, None, X).kind, NameKind::Key, "a blank name is none");
    }

    #[test]
    fn a_peer_calling_itself_what_a_registry_vouches_for_never_reads_like_it() {
        // R-S2's failure: a stranger names itself after a registry's name for another peer.
        let vouched = label_of(None, reg(), None, "2KGMVaaaa").text;
        let claimed = label_of(None, None, Some("entitychurch.org".into()), X).text;
        assert_ne!(vouched, claimed);
        assert!(claimed.contains("2KLvT") && !claimed.contains('✓'), "{claimed}");
    }

    #[test]
    fn only_a_registrys_name_and_an_own_claim_carry_a_note() {
        assert!(name_note(&NameKind::Yours).is_none() && name_note(&NameKind::Key).is_none());
        assert!(name_note(&NameKind::OwnClaim).is_some());
        assert!(name_note(&NameKind::Registry { issuer: "https://entitychurch.org/".into() }).is_some());
    }
}

/// Semantic category for one event-log message — used by the renderer
/// to color-code entries. Pre-classifying in the model keeps the
/// renderer pure (no string heuristics in DOM code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventCategory {
    /// Success: connections established, OK results, remote types fetched.
    Success,
    /// Failure: errors, FAIL markers, "failed" substring.
    Failure,
    /// Info: in-flight operations (Connecting, Listening, Fetching).
    Info,
    /// Anything else.
    Neutral,
}

impl EventCategory {
    /// Classify a raw event-log message into a semantic category.
    /// Same heuristics that were previously inlined in event_log,
    /// execute_console, and query_console DOM renderers.
    pub fn classify(msg: &str) -> Self {
        if msg.starts_with('\u{2190}') // ←
            || msg.starts_with("Connected") // i18n-ignore — log-prefix match key, not UI text
            || msg.starts_with("Remote types") // i18n-ignore — log-prefix match key, not UI text
            || msg.contains(" OK:")
        {
            Self::Success
        } else if msg.starts_with('\u{2717}') // ✗
            || msg.contains("FAIL")
            || msg.contains("failed")
            || msg.contains("error")
        {
            Self::Failure
        } else if msg.starts_with('\u{2192}') // →
            || msg.starts_with("Connecting") // i18n-ignore — log-prefix match key, not UI text
            || msg.starts_with("Listening") // i18n-ignore — log-prefix match key, not UI text
            || msg.starts_with("Fetching") // i18n-ignore — log-prefix match key, not UI text
        {
            Self::Info
        } else {
            Self::Neutral
        }
    }
}

/// One pre-classified event-log entry ready for rendering.
#[derive(Debug, Clone)]
pub struct EventEntry {
    pub message: String,
    pub category: EventCategory,
}

#[cfg(test)]
mod format_day_tests {
    use super::format_day;

    /// `format_day` is the instrument for `GUIDE-SERVING-MODE` §8's third state,
    /// so it is pinned against known epochs rather than trusted.
    ///
    /// The era arithmetic is the part worth testing: it shifts the year to start
    /// in March so the leap day falls at the end, which makes February 29 and the
    /// century rules (2000 is a leap year, 1900 and 2100 are not) the cases most
    /// likely to be wrong and least likely to be noticed in a UI label.
    #[test]
    fn a_published_at_renders_as_a_utc_day() {
        // Anchors: the epoch, and a timestamp already used as a fixture in
        // `content_site::cache`.
        assert_eq!(format_day(0), "1970-01-01");
        assert_eq!(format_day(1_700_000_000_123), "2023-11-14");

        // Sub-day precision is DISCARDED, not rounded: the label is a day, and a
        // millisecond before midnight is still that day.
        assert_eq!(format_day(86_400_000 - 1), "1970-01-01");
        assert_eq!(format_day(86_400_000), "1970-01-02");

        // Leap-year handling, where the era shift earns its keep.
        assert_eq!(format_day(951_782_400_000), "2000-02-29"); // a leap day
        assert_eq!(format_day(951_868_800_000), "2000-03-01"); // the day after
        assert_eq!(format_day(4_107_542_400_000), "2100-03-01"); // 2100 is NOT a leap year
    }
}
