//! **Install: hold an app's whole closure** (`B-257` I1–I2, `PROPOSAL-APP-CONVENTION-APPLICATION`
//! Amendment 4, design `DESIGN-2026-12-02-b` §6).
//!
//! Amendment 4: *installed* = **adopted AND held**. The closure is the release, its signature, the payload, and
//! every publisher-supplied dataset's index pages and the blobs they name, all enumerable by hash from the release.
//! A host **[MUST NOT]** say *installed* or *available offline* while any member is missing; partly held is
//! *downloading* or *incomplete*. And it **[MUST NOT]** say *works offline* about a release that declares network
//! reach or a `source` / `person` dataset.
//!
//! This module is the part that decides, and it is pure: [`plan`] walks the closure off what is held, [`census`]
//! counts what of it is held, and [`state`] names where the app stands. The fetching is the caller's, composed of
//! parts that already ship (`foreign_cache::ensure_content` for a blob and its chunks,
//! `foreign_cache::ensure_content_entity` for an index page, the awaited `closure_held_awaited` for *is it held*).
//! No SDK op holds a set of hashes from a publisher (`revision:pull` and `follow` are for other shapes), so the walk
//! is ours.
//!
//! ## What is and is not a member here
//!
//! - **The release** is held by construction: the plan is made from it.
//! - **The signature** is not counted. Adoption is R13-gated (`adoption::adopt` refuses an unattributed release), so
//!   an adopted release's signature is held already, and *installed* needs *adopted*.
//! - **The payload** is a member. Its size is not declared anywhere the plan can read before it is held, so it is
//!   counted, not weighed.
//! - **Every index page** is a member, and a page not yet held may name a `next`: the walk stops there and the plan
//!   says so ([`Plan::pages_unread`]). A plan with unread pages is never *installed*, whatever else is held.
//! - **Every blob** an index entry names, weighed by the entry's `bytes`. Several keys may share one blob.
//!
//! ⚠ **Percent is by bytes, not by member count**, where the publisher declared bytes: a closure of one 500 MB blob
//! and forty small pages is not 97% held when only the pages are.

use std::collections::{BTreeMap, BTreeSet};

use entity_hash::Hash;

use crate::domain::apps::datasets::{DatasetIndex, Supplier, Supply};
use crate::domain::apps::release::AppRelease;

/// ⭐ **The size line** (operator, 12-02: *"maybe 100 megabytes seems reasonable … we're kind of artificially
/// enforcing this"*). Above it an app is a *network app*: no Install button. **A provisional default, not a rule.**
pub const DEFAULT_SIZE_LINE: u64 = 100 * 1024 * 1024;

/// What holding one release takes, as far as what is held can say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub payload: Hash,
    /// Index pages the walk has reached, held or not, in walk order.
    pub pages: Vec<Hash>,
    /// Pages named and not readable yet. Their `next` (if any) is unknown, so
    /// the closure may be larger than this plan says until they are held.
    pub pages_unread: BTreeSet<Hash>,
    /// Every blob a read page names, with the bytes its entry declares. A blob
    /// named by two keys is weighed once.
    pub blobs: BTreeMap<Hash, u64>,
    /// The publisher's declared total for its datasets (`Dataset.bytes`), when
    /// every publisher dataset declares one — what the size line reads before
    /// anything is fetched.
    pub declared_bytes: Option<u64>,
}

impl Plan {
    /// Every member to hold, in fetch order: the payload, then the pages, then the blobs.
    pub fn members(&self) -> impl Iterator<Item = Hash> + '_ {
        std::iter::once(self.payload).chain(self.pages.iter().copied()).chain(self.blobs.keys().copied())
    }

    /// The walk reached the end of every index.
    pub fn complete(&self) -> bool {
        self.pages_unread.is_empty()
    }

    /// Is this release past `line`? Read off the declared bytes, else the blobs
    /// the walk has weighed so far.
    pub fn over_line(&self, line: u64) -> bool {
        self.declared_bytes.unwrap_or_else(|| self.blobs.values().sum()) > line
    }
}

/// ⭐ **Walk a release's closure** off what is held. `page` answers a held index
/// page; `None` is *not held yet*, which stops that chain and is reported as
/// unread, never as the end of the index.
pub fn plan(release: &AppRelease, page: impl Fn(&Hash) -> Option<DatasetIndex>) -> Plan {
    let mut out = Plan {
        payload: release.payload,
        pages: Vec::new(),
        pages_unread: BTreeSet::new(),
        blobs: BTreeMap::new(),
        declared_bytes: Some(0),
    };
    for d in &release.datasets {
        let Supply::FromPublisher(first) = d.supply() else { continue };
        out.declared_bytes = match (out.declared_bytes, d.bytes) {
            (Some(sum), Some(b)) => Some(sum + b),
            _ => None,
        };
        let mut next = Some(first);
        while let Some(h) = next.take() {
            // A chain that names a page twice is a loop; stop rather than spin.
            if out.pages.contains(&h) {
                break;
            }
            out.pages.push(h);
            match page(&h) {
                Some(idx) => {
                    for e in idx.entries.values() {
                        out.blobs.entry(e.blob).or_insert(e.bytes);
                    }
                    next = idx.next;
                }
                None => {
                    out.pages_unread.insert(h);
                }
            }
        }
    }
    out
}

/// ⛔ **May a host say *works offline* about this release?** Amendment 4: never
/// for one that declares network reach, or a dataset the person or a source
/// supplies — whatever is held.
pub fn offline_capable(release: &AppRelease) -> bool {
    release.requests.reach.is_offline()
        && release.datasets.iter().all(|d| d.supplier == Supplier::Publisher)
}

/// How much of a [`Plan`] is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Census {
    pub members: usize,
    pub held_members: usize,
    /// Declared bytes of the blobs, and of those held.
    pub bytes: u64,
    pub held_bytes: u64,
    /// The walk reached the end of every index.
    pub complete: bool,
}

impl Census {
    /// Every member held and the walk complete.
    pub fn all_held(&self) -> bool {
        self.complete && self.held_members == self.members
    }

    /// Percent held, by bytes where any are declared, else by members. ⚠
    /// **Never 100 unless [`Self::all_held`]**: a rounded 100 over a missing
    /// page is the claim Amendment 4 forbids.
    pub fn percent(&self) -> u8 {
        if self.all_held() {
            return 100;
        }
        let (part, whole) = if self.bytes > 0 {
            (self.held_bytes as u128, self.bytes as u128)
        } else {
            (self.held_members as u128, self.members.max(1) as u128)
        };
        ((part * 100 / whole.max(1)) as u8).min(99)
    }
}

/// Count what of `plan` is held. `held` is the caller's answer for one hash —
/// for a blob, its whole chunk closure (`closure_held_awaited`).
pub fn census(plan: &Plan, held: impl Fn(&Hash) -> bool) -> Census {
    let mut c = Census { members: 0, held_members: 0, bytes: 0, held_bytes: 0, complete: plan.complete() };
    for m in plan.members() {
        c.members += 1;
        let is_held = held(&m);
        if is_held {
            c.held_members += 1;
        }
        if let Some(b) = plan.blobs.get(&m) {
            c.bytes += b;
            if is_held {
                c.held_bytes += b;
            }
        }
    }
    c
}

/// ⭐ **What an install shows: a percent and, where they are known, bytes**
/// (`B-257` 12-02 (d) — the operator: *"you're not showing the percentage"*).
///
/// [`Census::percent`] weighs the dataset blobs a release declares; an app with
/// none is one member, its payload, so it read *0%* for the whole download and
/// then *Installed*. This adds what a pass learns as it goes: the payload's
/// size once its blob entity is read, and the bytes of the member in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub percent: u8,
    /// Bytes held, and the whole — `0` of `0` when no size is known yet, and a
    /// surface then says only the percent.
    pub held_bytes: u64,
    pub bytes: u64,
}

/// The payload's weight, once a pass has read its blob: its size, and whether
/// its whole chunk closure is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadWeight {
    pub bytes: u64,
    pub held: bool,
}

/// Combine `census`, the payload's weight and the bytes of the member being
/// fetched now. ⚠ **Never 100 unless [`Census::all_held`]**, as
/// [`Census::percent`]: an estimate rounding up is the claim Amendment 4 forbids.
///
/// `census` is `None` before any has been taken — a first install starts its
/// payload before the pass counts anything (`B-257` 12-02 (f): that is why the
/// operator saw no percent at all). The payload is then the whole known closure,
/// one member, not held, beside the dataset bytes the release `declared` — or
/// the whole read *0 B of 606 KB* (the payload) for a frame before the census
/// added 34 MB of data, measured in a browser.
pub fn progress(census: Option<&Census>, declared: u64, payload: Option<PayloadWeight>, in_flight: u64) -> Progress {
    let uncounted = Census { members: 1, held_members: 0, bytes: declared, held_bytes: 0, complete: false };
    let census = census.unwrap_or(&uncounted);
    let payload_bytes = payload.map_or(0, |p| p.bytes);
    let bytes = census.bytes + payload_bytes;
    if census.all_held() {
        return Progress { percent: 100, held_bytes: bytes, bytes };
    }
    let held = (census.held_bytes + payload.filter(|p| p.held).map_or(0, |p| p.bytes) + in_flight).min(bytes);
    if bytes == 0 {
        return Progress { percent: census.percent(), held_bytes: 0, bytes: 0 };
    }
    Progress { percent: ((held as u128 * 100 / bytes as u128) as u8).min(99), held_bytes: held, bytes }
}

/// ⭐ **Where an app stands for install** — the one place the words come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not adopted. Install is offered.
    NotInstalled,
    /// Not adopted and past the size line: a network app, no Install button.
    NetworkApp,
    /// Adopted and a hold pass is running.
    Downloading { percent: u8 },
    /// Adopted, nothing running, something missing.
    Incomplete { percent: u8 },
    /// Adopted and every member held. *Works offline* only when
    /// [`offline_capable`] also says so.
    Installed,
}

impl State {
    /// The `data-install` word a gate reads.
    pub fn word(self) -> &'static str {
        match self {
            Self::NotInstalled => "not-installed",
            Self::NetworkApp => "network-app",
            Self::Downloading { .. } => "downloading",
            Self::Incomplete { .. } => "incomplete",
            Self::Installed => "installed",
        }
    }
}

/// Name the state. `census` is `None` until one has been taken.
pub fn state(adopted: bool, census: Option<&Census>, running: bool, over_line: bool) -> State {
    if !adopted {
        return if over_line { State::NetworkApp } else { State::NotInstalled };
    }
    let percent = census.map(Census::percent).unwrap_or(0);
    match census {
        Some(c) if c.all_held() => State::Installed,
        _ if running => State::Downloading { percent },
        _ => State::Incomplete { percent },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::datasets::{Dataset, IndexEntry};

    fn h(b: u8) -> Hash {
        Hash::compute("test/x", &[b])
    }

    fn release(datasets: Vec<Dataset>) -> AppRelease {
        AppRelease {
            publisher: "zPeerPublisher".into(),
            id: "weather".into(),
            version: "1.0.0".into(),
            replaces: None,
            name: "Weather".into(),
            description: None,
            category: None,
            tags: Vec::new(),
            glyph: None,
            icon: None,
            preferred_size: None,
            payload_kind: crate::domain::apps::release::PayloadKind::WebDocument,
            requires_words: Vec::new(),
            payload: h(1),
            datasets,
            requests: crate::domain::apps::requests::AppRequests::NOTHING,
            saves_format: None,
        }
    }

    fn publisher(name: &str, index: Hash, bytes: Option<u64>) -> Dataset {
        Dataset { name: name.into(), supplier: Supplier::Publisher, index: Some(index), bytes, raw_bytes: None, format: None }
    }

    fn page(entries: &[(&str, u8, u64)], next: Option<Hash>) -> DatasetIndex {
        DatasetIndex {
            keys: None,
            entries: entries.iter().map(|(k, b, n)| (k.to_string(), IndexEntry { bytes: *n, raw_bytes: None, blob: h(*b) })).collect(),
            next,
        }
    }

    #[test]
    fn the_walk_follows_next_and_weighs_each_blob_once() {
        let r = release(vec![publisher("levels", h(10), Some(300))]);
        let pages = [(h(10), page(&[("a", 20, 100), ("b", 21, 100)], Some(h(11)))), (h(11), page(&[("c", 22, 100), ("d", 20, 100)], None))];
        let p = plan(&r, |x| pages.iter().find(|(k, _)| k == x).map(|(_, v)| v.clone()));
        assert_eq!(p.pages, vec![h(10), h(11)]);
        assert!(p.complete());
        assert_eq!(p.blobs.len(), 3, "`d` shares `a`'s blob");
        assert_eq!(p.members().count(), 1 + 2 + 3);
        assert_eq!(p.declared_bytes, Some(300));
    }

    #[test]
    fn an_unread_page_stops_its_chain_and_the_plan_is_not_complete() {
        let r = release(vec![publisher("levels", h(10), None)]);
        let p = plan(&r, |_| None);
        assert_eq!(p.pages, vec![h(10)]);
        assert!(!p.complete());
        assert_eq!(p.declared_bytes, None, "a dataset without bytes leaves the total undeclared");
        // Everything named is held, and it is still not installed: page 2 may exist.
        let c = census(&p, |_| true);
        assert!(!c.all_held());
        assert!(c.percent() < 100);
        assert_eq!(state(true, Some(&c), false, false), State::Incomplete { percent: c.percent() });
    }

    #[test]
    fn a_looping_chain_ends() {
        let r = release(vec![publisher("levels", h(10), None)]);
        let p = plan(&r, |x| Some(page(&[], Some(if *x == h(10) { h(11) } else { h(10) }))));
        assert_eq!(p.pages, vec![h(10), h(11)]);
    }

    fn payload_only(held: bool) -> Census {
        Census { members: 1, held_members: usize::from(held), bytes: 0, held_bytes: 0, complete: true }
    }

    #[test]
    fn a_payload_only_app_moves_with_the_bytes_in_flight() {
        // The 12-02 (d) report: one member, no declared bytes — the census alone
        // says 0 until the end.
        let c = payload_only(false);
        assert_eq!(c.percent(), 0);
        let w = Some(PayloadWeight { bytes: 1000, held: false });
        assert_eq!(progress(Some(&c), 0, w, 0), Progress { percent: 0, held_bytes: 0, bytes: 1000 });
        assert_eq!(progress(Some(&c), 0, w, 420).percent, 42);
        assert_eq!(progress(Some(&c), 0, w, 420).held_bytes, 420);
        // Every byte landed, the census not yet re-taken: still not 100.
        assert_eq!(progress(Some(&c), 0, w, 1000).percent, 99);
        // Held, by the census: 100, and the size is the whole.
        let done = progress(Some(&payload_only(true)), 0, Some(PayloadWeight { bytes: 1000, held: true }), 0);
        assert_eq!(done, Progress { percent: 100, held_bytes: 1000, bytes: 1000 });
    }

    #[test]
    fn progress_counts_the_payload_beside_the_datasets_and_never_overshoots() {
        let c = Census { members: 3, held_members: 1, bytes: 3000, held_bytes: 1000, complete: true };
        let w = Some(PayloadWeight { bytes: 1000, held: true });
        // 1000 payload + 1000 held blob + 500 in flight, of 4000.
        assert_eq!(progress(Some(&c), 0, w, 500), Progress { percent: 62, held_bytes: 2500, bytes: 4000 });
        // An in-flight estimate past the whole is clipped to it, and to 99.
        assert_eq!(progress(Some(&c), 0, w, 9_999), Progress { percent: 99, held_bytes: 4000, bytes: 4000 });
    }

    #[test]
    fn with_no_size_known_progress_is_the_census() {
        let c = Census { members: 4, held_members: 1, bytes: 0, held_bytes: 0, complete: true };
        assert_eq!(progress(Some(&c), 0, None, 0), Progress { percent: c.percent(), held_bytes: 0, bytes: 0 });
    }

    #[test]
    fn a_first_install_moves_before_any_census() {
        // 12-02 (f): the payload starts before the pass counts anything.
        let w = Some(PayloadWeight { bytes: 8_000_000, held: false });
        assert_eq!(progress(None, 0, w, 2_000_000), Progress { percent: 25, held_bytes: 2_000_000, bytes: 8_000_000 });
        // With declared datasets, the whole is both from the first frame.
        let small = Some(PayloadWeight { bytes: 600, held: false });
        assert_eq!(progress(None, 33_400, small, 300), Progress { percent: 0, held_bytes: 300, bytes: 34_000 });
        // Nothing known at all: 0 of 0, and a surface says only the percent.
        assert_eq!(progress(None, 0, None, 0), Progress { percent: 0, held_bytes: 0, bytes: 0 });
    }

    #[test]
    fn percent_is_by_bytes_and_never_rounds_to_100() {
        let r = release(vec![publisher("big", h(10), Some(1000))]);
        let pg = page(&[("model", 30, 999), ("tiny", 31, 1)], None);
        let p = plan(&r, |_| Some(pg.clone()));
        // Payload, the page and the tiny blob held; the 999-byte blob not.
        let c = census(&p, |x| *x != h(30));
        assert_eq!(c.percent(), 0, "1 of 1000 bytes is 0%, not 75% of the members");
        let c = census(&p, |x| *x != h(31));
        assert_eq!(c.percent(), 99, "999 of 1000 is 99, and only all of it is 100");
        let c = census(&p, |_| true);
        assert_eq!(c.percent(), 100);
        assert_eq!(state(true, Some(&c), false, false), State::Installed);
    }

    #[test]
    fn with_no_datasets_the_payload_alone_decides() {
        let r = release(vec![]);
        let p = plan(&r, |_| None);
        assert!(p.complete());
        assert_eq!(census(&p, |_| false).percent(), 0);
        assert_eq!(state(true, Some(&census(&p, |_| true)), false, false), State::Installed);
    }

    #[test]
    fn the_size_line_makes_a_network_app_and_only_before_adoption() {
        let r = release(vec![publisher("model", h(10), Some(DEFAULT_SIZE_LINE + 1))]);
        let p = plan(&r, |_| None);
        assert!(p.over_line(DEFAULT_SIZE_LINE));
        assert_eq!(state(false, None, false, true), State::NetworkApp);
        assert_eq!(state(false, None, false, false), State::NotInstalled);
        // A person who installed it anyway (a power user, a raised line) is not refused.
        assert_eq!(state(true, None, true, true), State::Downloading { percent: 0 });
    }

    #[test]
    fn offline_is_never_claimed_for_reach_or_a_persons_data() {
        let mut r = release(vec![]);
        assert!(offline_capable(&r));
        r.datasets.push(Dataset { name: "notes".into(), supplier: Supplier::Person, index: None, bytes: None, raw_bytes: None, format: None });
        assert!(!offline_capable(&r));
        let mut r = release(vec![]);
        r.requests.reach = crate::domain::apps::app_reach::Reach {
            connect: Some(crate::domain::apps::app_reach::Origins::Any),
            ..crate::domain::apps::app_reach::Reach::DENY
        };
        assert!(!offline_capable(&r));
    }
}
