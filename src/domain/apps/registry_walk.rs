//! **Search the registry** — which of a pinned registry's names publish apps,
//! read a few at a time (`B-257` chunk 3, `DESIGN-2026-12-02-a-…` §4.3).
//!
//! The walk composes parts that already ship: `enumerate_bounded` over the
//! registry's signed root lists its names, `resolve_name` turns each into a
//! publisher and an origin, `publication_probe::probe_one` asks that
//! publisher's signed root whether it binds §2.4's catalog, and
//! `foreign_cache::ensure_current` caches the catalog at the publisher's own
//! path in my store. **This module is the bookkeeping between those calls,
//! nothing else.**
//!
//! ## ⭐ The index holds PUBLISHERS, not apps
//!
//! §4.3 step 4 sketched an index of `{publisher, id, name, tags, …}` rows. It
//! is not built that way, on purpose: the catalog is already cached at
//! `/{publisher}/app/application/catalog` by step 3, and the launcher already
//! reads cards off it. A copy of its entries here would be a second answer to
//! *what does this publisher list*, stale the moment the catalog moved (AP82).
//! So a record says only **what one name carries** — its publisher, where it
//! is served, whether it publishes apps, and when that was read. The cards are
//! the catalogs'.
//!
//! ## Chunks, and what is new
//!
//! The operator, 2026-12-02: the walk goes in *"reasonable-sized chunks"*, and
//! needs *"some mechanism for tracking what's new and what's not new."* So:
//!
//! - a pass reads at most [`CHUNK`] names — never-read first, then the read
//!   longest ago once it is older than [`STALE_AFTER_MS`] ([`next_chunk`]);
//! - the name listing itself is re-enumerated on the same clock
//!   ([`needs_listing`]), so a name the registry binds later is found;
//! - a publisher whose catalog has not moved costs one pointer request when it
//!   is re-read (`ensure_current` is pointer-first).
//!
//! ⚠ **This is a per-reader walk, and it does not scale to a large registry.**
//! A shared, exchanged index is arch's question (§5 Q6); this walk is the first
//! measured consumer for it, not the answer.
//!
//! ## What the person is told (`EXTENSION-REGISTRY` §6a.3a)
//!
//! *Apps from publishers in {registry}*, never *all apps*; and while names are
//! unread, how many ([`Status`]). Every count is derived from the records under
//! the CURRENT listing, so a name the registry dropped stops counting (AP77).

use entity_sdk_port::port::HostPeer;
use crate::app_paths::{self, APP_ID};
use entity_entity::Entity;
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// Entity type of a registry's name listing — host-private, cache class.
pub const WALK_NAMES_TYPE: &str = "app/entity-browser/registry-walk-names"; // i18n-ignore — a type tag
/// Entity type of what one name was found to carry — host-private, cache class.
pub const WALK_READ_TYPE: &str = "app/entity-browser/registry-walk-read"; // i18n-ignore — a type tag

/// Names read per pass. Small on purpose: each is a resolve, a probe and a
/// catalog pointer, and the grid repaints after every one.
pub const CHUNK: usize = 8;

/// A read (or a listing) older than this is read again. Six hours: a person who
/// opens the scope twice in an afternoon pays for one walk.
pub const STALE_AFTER_MS: u64 = 6 * 60 * 60 * 1000;

/// What one name carries, as far as the walk established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Carries {
    /// The publisher's signed root binds §2.4's catalog.
    Apps,
    /// A **verified** negative: their signed root does not bind it.
    NoApps,
    /// We did not learn — the name did not resolve, it has no origin, or the
    /// publisher could not be asked. **Not a no**, and it is read again.
    Unknown(String),
}

impl Carries {
    fn word(&self) -> &str {
        match self {
            Carries::Apps => "apps",
            Carries::NoApps => "none",
            Carries::Unknown(_) => "unknown",
        }
    }
}

/// A registry's name listing, as last enumerated from its signed root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    pub names: Vec<String>,
    /// Whether the enumeration finished inside its budget. A partial listing is
    /// shown as partial, never as the registry's size.
    pub complete: bool,
    /// ms since epoch, host clock.
    pub at: u64,
}

/// What one name was found to carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub name: String,
    /// `None` when the name did not resolve.
    pub publisher: Option<String>,
    /// Where the publisher's static publish is served, from the binding.
    pub origin: Option<String>,
    pub carries: Carries,
    /// ms since epoch, host clock.
    pub at: u64,
}

fn text(v: &str) -> ciborium::Value {
    ciborium::Value::Text(v.to_string())
}

fn decode_map(entity: &Entity, ty: &str) -> Option<Vec<(ciborium::Value, ciborium::Value)>> {
    if entity.entity_type != ty {
        return None;
    }
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    value.into_map().ok()
}

fn field<'a>(map: &'a [(ciborium::Value, ciborium::Value)], k: &str) -> Option<&'a ciborium::Value> {
    map.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v)
}

fn int(map: &[(ciborium::Value, ciborium::Value)], k: &str) -> u64 {
    field(map, k).and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i).ok()).unwrap_or(0)
}

fn opt_text(map: &[(ciborium::Value, ciborium::Value)], k: &str) -> Option<String> {
    field(map, k).and_then(|v| v.as_text()).map(str::to_string)
}

impl Names {
    pub fn to_entity(&self) -> Result<Entity, String> {
        let map = vec![
            (text("names"), ciborium::Value::Array(self.names.iter().map(|n| text(n)).collect())),
            (text("complete"), ciborium::Value::Bool(self.complete)),
            (text("at"), ciborium::Value::Integer(self.at.into())),
        ];
        Entity::new(WALK_NAMES_TYPE, entity_ecf::to_ecf(&ciborium::Value::Map(map))).map_err(|e| format!("registry walk: {e}"))
    }

    /// `None` for anything that is not one of ours (AP42).
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        let map = decode_map(entity, WALK_NAMES_TYPE)?;
        let names = field(&map, "names")?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_text())
            .filter(|n| usable_name(n))
            .map(str::to_string)
            .collect();
        let complete = field(&map, "complete").and_then(|v| v.as_bool()).unwrap_or(false);
        Some(Self { names, complete, at: int(&map, "at") })
    }
}

impl Read {
    pub fn to_entity(&self) -> Result<Entity, String> {
        let mut map = vec![
            (text("name"), text(&self.name)),
            (text("carries"), text(self.carries.word())),
            (text("at"), ciborium::Value::Integer(self.at.into())),
        ];
        if let Some(p) = &self.publisher {
            map.push((text("publisher"), text(p)));
        }
        if let Some(o) = &self.origin {
            map.push((text("origin"), text(o)));
        }
        if let Carries::Unknown(why) = &self.carries {
            map.push((text("why"), text(why)));
        }
        Entity::new(WALK_READ_TYPE, entity_ecf::to_ecf(&ciborium::Value::Map(map))).map_err(|e| format!("registry walk: {e}"))
    }

    /// `None` for anything that is not one of ours (AP42). An unknown
    /// `carries` word — a newer build's — reads as *unknown*, so it is read
    /// again rather than believed.
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        let map = decode_map(entity, WALK_READ_TYPE)?;
        let carries = match opt_text(&map, "carries").as_deref() {
            Some("apps") => Carries::Apps,
            Some("none") => Carries::NoApps,
            _ => Carries::Unknown(opt_text(&map, "why").unwrap_or_default()),
        };
        Some(Self {
            name: opt_text(&map, "name")?,
            publisher: opt_text(&map, "publisher"),
            origin: opt_text(&map, "origin"),
            carries,
            at: int(&map, "at"),
        })
    }
}

/// A name that can be a path segment. A registry name is normalized before it
/// is bound, so a `/` is not a name we were given — it is skipped, never
/// written somewhere its text chose.
pub fn usable_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && name != "." && name != ".."
}

/// The registry's listing, as last enumerated — `None` before the first walk.
pub fn names(port: &dyn HostPeer, registry: &str) -> Option<Names> {
    let me = &port.peer_id();
    port.read(&app_paths::registry_walk_names_path(APP_ID, me, registry)).entity()
        .and_then(|e| Names::from_entity(&e))
}

/// Every read under the registry's prefix, by name. ⚠ A record whose body
/// names another name than its key is skipped: the key is what the next read
/// overwrites, so the two must agree.
pub fn reads(port: &dyn HostPeer, registry: &str) -> std::collections::BTreeMap<String, Read> {
    let me = &port.peer_id();
    let prefix = app_paths::registry_walk_reads_prefix(APP_ID, me, registry);
    let mut out = std::collections::BTreeMap::new();
    for entry in port.list(&prefix) {
        let Some(key) = entry.path.strip_prefix(&prefix) else { continue };
        if !usable_name(key) {
            continue;
        }
        let Some(read) = port.read(&entry.path).entity().and_then(|e| Read::from_entity(&e)) else { continue };
        if read.name == key {
            out.insert(key.to_string(), read);
        }
    }
    out
}

/// Whether the listing must be enumerated (again) before a pass.
pub fn needs_listing(names: Option<&Names>, now: u64) -> bool {
    match names {
        None => true,
        Some(n) => now.saturating_sub(n.at) >= STALE_AFTER_MS,
    }
}

/// Whether a read is due again. An *unknown* waits the same clock as an
/// answer: a publisher that was down is not asked again on every open.
fn due(read: &Read, now: u64) -> bool {
    now.saturating_sub(read.at) >= STALE_AFTER_MS
}

/// ⭐ **The next names to read, at most `chunk` of them**: every never-read
/// name first, in listing order, then due reads oldest first. Only names in the
/// CURRENT listing are candidates (AP77).
pub fn next_chunk(
    names: &Names,
    reads: &std::collections::BTreeMap<String, Read>,
    now: u64,
    chunk: usize,
) -> Vec<String> {
    let mut unread: Vec<&String> = names.names.iter().filter(|n| !reads.contains_key(*n)).collect();
    let mut due_reads: Vec<&Read> =
        names.names.iter().filter_map(|n| reads.get(n)).filter(|r| due(r, now)).collect();
    due_reads.sort_by_key(|r| r.at);
    unread.truncate(chunk);
    let mut out: Vec<String> = unread.into_iter().cloned().collect();
    out.extend(due_reads.into_iter().take(chunk - out.len()).map(|r| r.name.clone()));
    out
}

/// What the scope says about the walk. Every count is over the CURRENT
/// listing — the same population the grid's publishers come from (AP83).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Names in the listing.
    pub names: usize,
    /// Names read at least once.
    pub read: usize,
    /// Distinct publishers found carrying apps.
    pub publishers_with_apps: usize,
    /// Whether the listing itself finished inside its budget.
    pub listing_complete: bool,
}

impl Status {
    pub fn not_read(&self) -> usize {
        self.names - self.read
    }
}

/// [`Status`], derived.
pub fn status(names: &Names, reads: &std::collections::BTreeMap<String, Read>) -> Status {
    let current: Vec<&Read> = names.names.iter().filter_map(|n| reads.get(n)).collect();
    Status {
        names: names.names.len(),
        read: current.len(),
        publishers_with_apps: publishers(names, reads).len(),
        listing_complete: names.complete,
    }
}

/// ⭐ **The publishers whose apps the scope shows** — one row per publisher
/// (two names bound to one publisher are one catalog), with the origin the
/// binding gave. Only names in the current listing whose last read found apps.
pub fn publishers(names: &Names, reads: &std::collections::BTreeMap<String, Read>) -> Vec<(String, Option<String>)> {
    let mut out: std::collections::BTreeMap<String, Option<String>> = std::collections::BTreeMap::new();
    for read in names.names.iter().filter_map(|n| reads.get(n)) {
        if read.carries != Carries::Apps {
            continue;
        }
        let Some(p) = &read.publisher else { continue };
        let slot = out.entry(p.clone()).or_insert(None);
        if slot.is_none() {
            slot.clone_from(&read.origin);
        }
    }
    out.into_iter().collect()
}

/// The walk's publishers for the pinned registry, read off the store.
pub fn sources(port: &dyn HostPeer, registry: &str) -> Vec<(String, Option<String>)> {
    match names(port, registry) {
        Some(n) => publishers(&n, &reads(port, registry)),
        None => Vec::new(),
    }
}

/// Where the walk found `publisher` served, if it did — the fallback for an
/// app the person ran from the registry scope, whose publisher they never added
/// and whose name they never looked up.
pub fn origin_of(port: &dyn HostPeer, registry: &str, publisher: &str) -> Option<String> {
    sources(port, registry).into_iter().find(|(p, _)| p == publisher).and_then(|(_, o)| o)
}

/// The trie prefix a registry publishes its by-name index under. The key set
/// under it **is** the name set (`EXTENSION-TREE` §3.1). The Registry Browser
/// lists the same prefix.
pub const BY_NAME_PREFIX: &str = "system/registry/binding/by-name/";

/// Everything one pass needs, captured **before** the spawn — nothing borrows
/// `Peers` across an await (`foreign_cache::HeldHash`'s rule).
pub struct Pass {
    pub me: String,
    pub registry: String,
    /// The pinned registry's own session.
    pub session: std::rc::Rc<crate::domain::content_site::signed_fetch::SignedSession>,
    pub names: Option<Names>,
    pub reads: std::collections::BTreeMap<String, Read>,
    /// What I hold of each publisher's catalog now. A publisher absent here is
    /// fetched whole, once.
    pub held: std::collections::BTreeMap<String, crate::domain::content_site::foreign_cache::HeldHash>,
    pub writer: crate::adapters::entity::dispatch_handle::DispatchHandle,
    pub policy: crate::domain::content_site::named_site::ResolverPolicy,
    pub now: u64,
    /// How many names this pass reads.
    pub chunk: usize,
}

/// ⭐ **One pass of the walk**: enumerate the listing if it is due, then read
/// the next chunk of names, one at a time, writing each read as it lands and
/// calling `landed` so the grid repaints as publishers arrive.
///
/// Sequential, for `publication_probe::probe_all`'s reason: each publisher has
/// one `SignedSession` holding one `seq` floor, and a person watching the grid
/// fill is better served by a steady arrival than by a burst.
///
/// Returns how many names were read.
pub async fn run_pass(src: &dyn crate::domain::content_site::http_poll::BinSource, pass: Pass, landed: impl Fn()) -> usize {
    use crate::domain::content_site::foreign_cache::{ensure_current, Currency, ForeignArtifact, HeldHash};
    use crate::domain::publication_probe::{probe_one, Publishes};

    let Pass { me, registry, session, mut names, reads, held, writer, policy, now, chunk } = pass;
    if needs_listing(names.as_ref(), now) {
        match session
            .enumerate_bounded(src, BY_NAME_PREFIX, crate::domain::content_site::signed_fetch::DEFAULT_ENUMERATION_BUDGET)
            .await
        {
            Ok(e) => {
                let mut listed: Vec<String> = e
                    .keys
                    .iter()
                    .filter_map(|k| k.rsplit('/').next())
                    .filter(|n| usable_name(n))
                    .map(str::to_string)
                    .collect();
                listed.dedup();
                let fresh = Names { names: listed, complete: e.complete, at: now };
                if let Ok(entity) = fresh.to_entity() {
                    if let Err(e) = writer.put_wait(app_paths::registry_walk_names_path(APP_ID, &me, &registry), entity).await {
                        tracing::warn!(registry = %registry, error = %e, "registry walk: the listing was not kept");
                    }
                }
                names = Some(fresh);
                landed();
            }
            // ⛔ A failed listing is not an empty registry. The old listing, if
            // any, stands, and the pass reads from it.
            Err(e) => tracing::warn!(registry = %registry, error = %e, "registry walk: the listing failed"),
        }
    }
    let Some(names) = names else { return 0 };
    let todo = next_chunk(&names, &reads, now, chunk);
    let apps_viewer = crate::domain::open_target::viewers()
        .iter()
        .find(|v| v.window_type == crate::domain::open_target::APPS)
        .expect("the Apps viewer is registered");

    for name in &todo {
        let read = match crate::domain::content_site::named_site::resolve_name(src, &session, name, now, &policy).await {
            Err(e) => Read { name: name.clone(), publisher: None, origin: None, carries: Carries::Unknown(e.to_string()), at: now },
            Ok(target) => {
                let carries = match &target.origin {
                    None => Carries::Unknown("no origin in the binding".into()), // i18n-ignore — a stored reason, not UI text
                    Some(origin) => match crate::domain::content_site::session_cache::session_for(&target.peer_id, origin) {
                        None => Carries::Unknown("no key in the peer id".into()), // i18n-ignore — a stored reason
                        Some(theirs) => match probe_one(src, &theirs, &target.peer_id, apps_viewer).await.outcome {
                            Publishes::Yes { .. } => {
                                // Cache the catalog now, so the card is there when
                                // the grid repaints — pointer-first, so a catalog
                                // that has not moved costs one small request.
                                let art = ForeignArtifact::ApplicationCatalog { peer: target.peer_id.clone() };
                                let h = held.get(&target.peer_id).copied().unwrap_or_else(HeldHash::none);
                                match ensure_current(src, &writer, h, origin, &art, entity_sdk::exchange::Trigger::Need).await {
                                    Currency::Fetched(_) | Currency::Unchanged => Carries::Apps,
                                    // Whatever the source's outcome, the held copy stands (`B-326`).
                                    Currency::Unavailable(o) => Carries::Unknown(format!("catalog: {}", crate::domain::content_site::foreign_cache::outcome_words(&o))),
                                    Currency::NotKept(e) => Carries::Unknown(format!("catalog not kept: {e}")),
                                    // The probe said yes and the root, asked a moment
                                    // later, says not bound: the publisher dropped it.
                                    Currency::Unbound => Carries::NoApps,
                                    // A timer's answer; this pass runs on need.
                                    Currency::NotLooked => Carries::Unknown("catalog: not looked".into()),
                                }
                            }
                            Publishes::No => Carries::NoApps,
                            other => Carries::Unknown(other.word().to_string()),
                        },
                    },
                };
                Read { name: name.clone(), publisher: Some(target.peer_id), origin: target.origin, carries, at: now }
            }
        };
        tracing::info!(registry = %registry, name = %name, carries = %read.carries.word(), "registry walk: read");
        if let Ok(entity) = read.to_entity() {
            if let Err(e) = writer.put_wait(app_paths::registry_walk_read_path(APP_ID, &me, &registry, name), entity).await {
                tracing::warn!(name = %name, error = %e, "registry walk: a read was not kept");
            }
        }
        landed();
    }
    todo.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use std::collections::BTreeMap;

    const H: u64 = 60 * 60 * 1000;

    fn listing(names: &[&str]) -> Names {
        Names { names: names.iter().map(|n| n.to_string()).collect(), complete: true, at: 0 }
    }

    fn read(name: &str, publisher: &str, carries: Carries, at: u64) -> Read {
        Read {
            name: name.into(),
            publisher: Some(publisher.into()),
            origin: Some(format!("https://{name}")),
            carries,
            at,
        }
    }

    fn by_name(rs: Vec<Read>) -> BTreeMap<String, Read> {
        rs.into_iter().map(|r| (r.name.clone(), r)).collect()
    }

    #[test]
    fn records_round_trip_and_refuse_another_type() {
        let n = Names { names: vec!["a.example".into(), "b.example".into()], complete: false, at: 5 };
        assert_eq!(Names::from_entity(&n.to_entity().unwrap()), Some(n));
        for r in [
            read("a.example", "2KA", Carries::Apps, 7),
            read("b.example", "2KB", Carries::NoApps, 8),
            Read { name: "c.example".into(), publisher: None, origin: None, carries: Carries::Unknown("down".into()), at: 9 },
        ] {
            assert_eq!(Read::from_entity(&r.to_entity().unwrap()), Some(r));
        }
        let other = Entity::new("app/entity-browser/app-ran", vec![0xa0]).unwrap();
        assert_eq!(Read::from_entity(&other), None);
        assert_eq!(Names::from_entity(&other), None);
    }

    /// A name that would choose its own path is never a name we read.
    #[test]
    fn a_name_with_a_slash_is_dropped_from_the_listing() {
        let n = Names { names: vec!["ok.example".into(), "../etc".into(), "".into()], complete: true, at: 0 };
        assert_eq!(Names::from_entity(&n.to_entity().unwrap()).unwrap().names, vec!["ok.example".to_string()]);
    }

    /// ⭐ The chunk: never-read names first, then the oldest due read, and
    /// never more than asked for — the operator's *reasonable-sized chunks*.
    #[test]
    fn a_pass_reads_unread_names_first_then_the_oldest_stale_ones_and_stops_at_the_chunk() {
        let names = listing(&["a", "b", "c", "d", "e"]);
        let now = 100 * H;
        let reads = by_name(vec![
            read("a", "2KA", Carries::Apps, now - 7 * H),  // stale
            read("b", "2KB", Carries::Apps, now - H),      // fresh
            read("c", "2KC", Carries::NoApps, now - 9 * H), // stale, older
        ]);
        assert_eq!(next_chunk(&names, &reads, now, 8), vec!["d", "e", "c", "a"]);
        assert_eq!(next_chunk(&names, &reads, now, 3), vec!["d", "e", "c"]);
        assert_eq!(next_chunk(&names, &reads, now, 1), vec!["d"]);
    }

    #[test]
    fn nothing_is_due_when_every_name_was_read_recently() {
        let names = listing(&["a", "b"]);
        let reads = by_name(vec![read("a", "2KA", Carries::Apps, 10 * H), read("b", "2KB", Carries::NoApps, 10 * H)]);
        assert!(next_chunk(&names, &reads, 11 * H, CHUNK).is_empty());
        assert!(!needs_listing(Some(&Names { at: 10 * H, ..names.clone() }), 11 * H));
        assert!(needs_listing(Some(&Names { at: 10 * H, ..names }), 17 * H));
        assert!(needs_listing(None, 0));
    }

    /// ⭐ AP77/AP83: a name the registry stopped binding stops counting, and
    /// the counts are over the same population the publishers come from.
    #[test]
    fn counts_and_publishers_are_over_the_current_listing_only() {
        let names = listing(&["a", "b", "c"]);
        let reads = by_name(vec![
            read("a", "2KA", Carries::Apps, 1),
            read("b", "2KB", Carries::NoApps, 1),
            read("gone", "2KG", Carries::Apps, 1),
        ]);
        let s = status(&names, &reads);
        assert_eq!(s, Status { names: 3, read: 2, publishers_with_apps: 1, listing_complete: true });
        assert_eq!(s.not_read(), 1);
        assert_eq!(publishers(&names, &reads), vec![("2KA".to_string(), Some("https://a".to_string()))]);
    }

    /// Two names bound to one publisher are one catalog, read once.
    #[test]
    fn two_names_for_one_publisher_are_one_row() {
        let names = listing(&["a", "b"]);
        let reads = by_name(vec![read("a", "2KA", Carries::Apps, 1), read("b", "2KA", Carries::Apps, 1)]);
        assert_eq!(publishers(&names, &reads).len(), 1);
        assert_eq!(status(&names, &reads).publishers_with_apps, 1);
    }

    /// An unknown is not a no, and not a yes: it lists nothing.
    #[test]
    fn an_unknown_lists_nothing() {
        let names = listing(&["a"]);
        let reads = by_name(vec![Read {
            name: "a".into(),
            publisher: Some("2KA".into()),
            origin: None,
            carries: Carries::Unknown("down".into()),
            at: 1,
        }]);
        assert!(publishers(&names, &reads).is_empty());
    }

    #[tokio::test]
    async fn reads_skip_a_record_filed_under_another_name() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let reg = "2KReg";
        let liar = read("b.example", "2KB", Carries::Apps, 1);
        peers.seed_write(&me, app_paths::registry_walk_read_path(APP_ID, &me, reg, "a.example"), liar.to_entity().unwrap());
        let honest = read("c.example", "2KC", Carries::Apps, 1);
        peers.seed_write(&me, app_paths::registry_walk_read_path(APP_ID, &me, reg, "c.example"), honest.to_entity().unwrap());
        let got = reads(&peers.folder_peer(&me), reg);
        assert_eq!(got.into_values().collect::<Vec<_>>(), vec![honest]);
    }

    #[tokio::test]
    async fn sources_come_off_the_store_and_origin_of_finds_one() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let reg = "2KReg";
        assert!(sources(&peers.folder_peer(&me), reg).is_empty(), "no walk yet, no publishers");
        peers.seed_write(&me, app_paths::registry_walk_names_path(APP_ID, &me, reg), listing(&["a"]).to_entity().unwrap());
        peers.seed_write(
            &me,
            app_paths::registry_walk_read_path(APP_ID, &me, reg, "a"),
            read("a", "2KA", Carries::Apps, 1).to_entity().unwrap(),
        );
        assert_eq!(sources(&peers.folder_peer(&me), reg), vec![("2KA".to_string(), Some("https://a".to_string()))]);
        assert_eq!(origin_of(&peers.folder_peer(&me), reg, "2KA").as_deref(), Some("https://a"));
        assert_eq!(origin_of(&peers.folder_peer(&me), reg, "2KZ"), None);
    }
}
