//! **The adoption record — what a person installed** (`B-81`,
//! `PROPOSAL-APP-CONVENTION-APPLICATION` §2.5).
//!
//! Until this module, *"what do I have"* was recomputed from the origins
//! registry on every render: nothing recorded an act, nothing pinned a release
//! on the person's side, so *is there an update*, *how do I get rid of it* and
//! *does it survive the publisher changing their catalog* had no answer.
//!
//! ## The shape is the convention's, not ours
//!
//! ```cddl
//! adoption = {
//!   app:        pinned-ref,   ; peer = the publisher; hash = the release TAKEN
//!   id:         app-id,
//!   source:     live-ref,     ; peer = the publisher; path = its catalog
//!   ? taken_at: uint,         ; DISPLAY ONLY
//!   ? granted:  requests,     ; not written yet — see below
//!   ? datasets: [...],        ; not written yet
//! }
//! ```
//!
//! ⛔ **Where it lives is pinned** (§2.5, §10 Q3 closed in DRAFT 5):
//! `adoptions/{id}-{h}` in the person's space, `{id}-{h}` R12's key segment
//! ([`crate::domain::apps::identity::state_key_segment`]). Not under `app/entity-browser/`
//! — this is a convention path, so a second host on the same identity finds it
//! — and **[MUST NOT]** be app-writable: the record will carry `granted`, and
//! an app that could write its own adoption could widen its own authority (R6).
//!
//! ## Three gates this module keeps
//!
//! - **R13: only an attributed release is adopted.** [`adopt`] takes the
//!   [`ExchangeDisposition`] and refuses `ListableOnly`, so a caller cannot
//!   forget to ask.
//! - **An update is a release whose `replaces` chain names the taken one**;
//!   anything else is **different, not newer** ([`standing`]). A stale or
//!   withheld catalog must not be able to offer a silent rollback.
//! - **R8: removing an adoption removes the record and nothing else.** The
//!   publisher's bytes are a cache (reclaimable), the app's saves are its
//!   private state (removed only if the person is told — this host does not
//!   remove them at all), and the person's files are never touched.
//!
//! ## `granted` is absent, and that is R5, not a gap in R6
//!
//! No request is wired to a provider yet (`crate::domain::apps::requests`' module doc:
//! *"a declaration read as a grant is R5 inverted"*), so there is nothing the
//! person granted to record. An absent `granted` grants nothing. ⚠ When the
//! grant store lands, `granted` is written here and **an update never widens
//! it** (R6). Unknown fields — including a `granted` another host wrote — are
//! **preserved** on rewrite ([`Adoption::extra`]).
//!
//! `taken_at` orders nothing (§2.5 [MUST NOT]): display only.

use crate::domain::apps::foreign::ExchangeDisposition;
use crate::base::entity_ref::EntityRef;
use crate::adapters::entity::peers::Peers;
use entity_entity::Entity;
use entity_hash::Hash;

/// Entity type — the convention's (§2.5).
pub const ADOPTION_TYPE: &str = "app/application/adoption"; // i18n-ignore — a type tag
/// The segment under the person's own peer (§2.5).
pub const ADOPTIONS_SEGMENT: &str = "adoptions"; // i18n-ignore — a tree path segment
/// Where a publisher's catalog lives, peer-relative — the record's `source`.
const CATALOG_PATH: &str = "/app/application/catalog"; // i18n-ignore — a tree path

/// `"/{me}/adoptions/"`.
pub fn adoptions_prefix(me: &str) -> String {
    format!("/{me}/{ADOPTIONS_SEGMENT}/")
}

/// `"/{me}/adoptions/{id}-{h}"` — R12's segment, a function of `{publisher, id}`
/// only, never the release.
pub fn adoption_path(me: &str, publisher: &str, id: &str) -> String {
    format!("{}{}", adoptions_prefix(me), crate::domain::apps::identity::state_key_segment(publisher, id))
}

/// One app a person installed.
#[derive(Debug, Clone, PartialEq)]
pub struct Adoption {
    pub publisher: String,
    pub id: String,
    /// The release TAKEN — what this host runs for this app.
    pub release: Hash,
    /// ms since epoch, host clock — display only.
    pub taken_at: Option<u64>,
    /// Every field this host does not write (`granted`, `datasets`, a later
    /// draft's), kept **as read** so a rewrite never drops another host's
    /// facts (core §2.10).
    pub extra: Vec<(ciborium::Value, ciborium::Value)>,
}

/// Why a record did not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdoptionError {
    NotAnAdoption,
    Malformed(&'static str),
}

const KNOWN: [&str; 4] = ["app", "id", "source", "taken_at"];

impl Adoption {
    pub fn to_entity(&self) -> Entity {
        use ciborium::Value;
        let text = |s: &str| Value::Text(s.to_string());
        let mut map = vec![
            (text("app"), EntityRef::pin(&self.publisher, self.release).to_value()),
            (text("id"), text(&self.id)),
            (text("source"), EntityRef::live(&self.publisher, CATALOG_PATH).to_value()),
        ];
        if let Some(t) = self.taken_at {
            map.push((text("taken_at"), Value::Integer(t.into())));
        }
        map.extend(self.extra.iter().cloned());
        // Canonical bytes: the same record hashes the same (AP43).
        Entity::new(ADOPTION_TYPE, entity_ecf::to_ecf(&Value::Map(map))).expect("an adoption encodes")
    }

    pub fn from_entity(entity: &Entity) -> Result<Self, AdoptionError> {
        if entity.entity_type != ADOPTION_TYPE {
            return Err(AdoptionError::NotAnAdoption);
        }
        let value: ciborium::Value =
            ciborium::from_reader(entity.data.as_slice()).map_err(|_| AdoptionError::Malformed("not CBOR"))?;
        let map = value.as_map().ok_or(AdoptionError::Malformed("not a map"))?;
        let get = |k: &str| map.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v);
        let (publisher, release) = match get("app").map(EntityRef::from_value) {
            Some(Ok(EntityRef::Pinned { peer, hash, .. })) => (peer, hash),
            Some(_) => return Err(AdoptionError::Malformed("app is not a pinned reference")),
            None => return Err(AdoptionError::Malformed("no app")),
        };
        let id = get("id").and_then(|v| v.as_text()).ok_or(AdoptionError::Malformed("no id"))?.to_string();
        if !crate::domain::apps::release::is_app_id(&id) {
            return Err(AdoptionError::Malformed("id is not an app id"));
        }
        let taken_at = get("taken_at").and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i).ok());
        let extra = map.iter().filter(|(k, _)| !k.as_text().is_some_and(|k| KNOWN.contains(&k))).cloned().collect();
        Ok(Self { publisher, id, release, taken_at, extra })
    }
}

/// Every app this profile installed, sorted by key. A row whose key is not
/// R12's segment for its own body is skipped — the key is what [`remove`]
/// deletes and what [`get`] finds, so the two must agree.
pub fn list(peers: &Peers, me: &str) -> Vec<Adoption> {
    let prefix = adoptions_prefix(me);
    let mut out = std::collections::BTreeMap::new();
    for entry in peers.tree_listing(me, &prefix) {
        let Some(key) = entry.path.strip_prefix(&prefix) else { continue };
        if key.is_empty() || key.contains('/') {
            continue;
        }
        let Some(a) = peers.get_entity(me, &entry.path).and_then(|e| Adoption::from_entity(&e).ok()) else { continue };
        if crate::domain::apps::identity::state_key_segment(&a.publisher, &a.id) == key {
            out.insert(key.to_string(), a);
        }
    }
    out.into_values().collect()
}

/// The adoption of `{publisher, id}`, if this profile installed it.
pub fn get(peers: &Peers, me: &str, publisher: &str, id: &str) -> Option<Adoption> {
    let a = peers.get_entity(me, &adoption_path(me, publisher, id)).and_then(|e| Adoption::from_entity(&e).ok())?;
    (a.publisher == publisher && a.id == id).then_some(a)
}

/// Why [`adopt`] wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdoptRefusal {
    /// R13: the release is not attributed to its publisher — no signature
    /// held, or one that does not check out.
    Unattributed,
    NotAnAppId,
    /// The installed record is held and not read yet (`B-161`): a rewrite now
    /// would drop `granted` and every other field it does not set.
    NotReadYet,
}

/// **Install** — or move an installed app to `release` (an update, or a
/// switch the person chose). R13 is checked here, so no caller can skip it.
/// A rewrite keeps every field it does not set (`granted` above all: R6, a
/// grant is never widened by an update — and never dropped by one).
pub fn adopt(
    peers: &Peers,
    me: &str,
    publisher: &str,
    id: &str,
    release: Hash,
    disposition: &ExchangeDisposition,
    now_ms: u64,
) -> Result<(), AdoptRefusal> {
    if !disposition.may_adopt() {
        return Err(AdoptRefusal::Unattributed);
    }
    if !crate::domain::apps::release::is_app_id(id) {
        return Err(AdoptRefusal::NotAnAppId);
    }
    // ⛔ B-178: over what was read, so a grant another host wrote meanwhile
    // is re-read and kept, never written over.
    let (publisher, id) = (publisher.to_string(), id.to_string());
    let path = adoption_path(me, &publisher, &id);
    let written = peers.rewrite(me, path, move |now| {
        let prior = now.and_then(|e| Adoption::from_entity(e).ok()).filter(|a| a.publisher == publisher && a.id == id);
        let record = match prior {
            Some(prior) => Adoption { release, taken_at: Some(now_ms), ..prior },
            None => Adoption { publisher: publisher.clone(), id: id.clone(), release, taken_at: Some(now_ms), extra: Vec::new() },
        };
        Some(record.to_entity())
    });
    match written {
        crate::adapters::entity::peers::Rewrite::NotYet => Err(AdoptRefusal::NotReadYet),
        _ => Ok(()),
    }
}

/// **Uninstall** — the record, and only the record (R8). The release and
/// payload stay as a cache; saves stay under R12's key; the person's files are
/// not this module's to touch.
pub fn remove(peers: &Peers, me: &str, publisher: &str, id: &str) {
    peers.seed_remove(me, adoption_path(me, publisher, id));
}

/// How far a `replaces` walk goes before it calls the listed release
/// different. A chain this long is somebody's bug or somebody's attack.
pub const MAX_CHAIN: usize = 32;

/// **An installed app, against what its publisher lists now.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Not installed.
    NotInstalled,
    /// The listed release is the one taken.
    Current,
    /// ⭐ The listed release names the taken one in its `replaces` chain —
    /// newer, from the same line. Offered as an update.
    Update { listed: Hash },
    /// The listed release does **not** descend from the taken one: different,
    /// not newer. Shown as such — never offered as an update (§2.5).
    Different { listed: Hash },
    /// The walk needs a release this host does not hold yet — fetch `missing`
    /// and ask again. Neither an update nor different until then.
    Checking { listed: Hash, missing: Hash },
    /// Installed, and the publisher's catalog no longer lists it. Unlisting is
    /// not erasure (R11): the person keeps what they took.
    Unlisted,
}

/// [`Standing`] of an app. `replaces_of(h)` is `None` when release `h` is not
/// held, `Some(None)` when it is held and replaces nothing, `Some(Some(p))`
/// when it replaces `p`.
pub fn standing(
    taken: Option<&Adoption>,
    listed: Option<Hash>,
    replaces_of: impl Fn(&Hash) -> Option<Option<Hash>>,
) -> Standing {
    let Some(taken) = taken else { return Standing::NotInstalled };
    let Some(listed) = listed else { return Standing::Unlisted };
    if listed == taken.release {
        return Standing::Current;
    }
    let mut at = listed;
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..MAX_CHAIN {
        if !seen.insert(at) {
            break; // a cycle descends from nothing
        }
        match replaces_of(&at) {
            None => return Standing::Checking { listed, missing: at },
            Some(None) => break,
            Some(Some(prev)) if prev == taken.release => return Standing::Update { listed },
            Some(Some(prev)) => at = prev,
        }
    }
    Standing::Different { listed }
}

impl Standing {
    /// A stable word per arm — the detail view's `data-standing`, for a gate.
    pub fn word(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not-installed", // i18n-ignore — a diagnostic key
            Self::Current => "current",            // i18n-ignore
            Self::Update { .. } => "update",       // i18n-ignore
            Self::Different { .. } => "different", // i18n-ignore
            Self::Checking { .. } => "checking",   // i18n-ignore
            Self::Unlisted => "unlisted",          // i18n-ignore
        }
    }

    /// **What the person may press.** `take` is the listed release, under a
    /// name that says what taking it is; `None` when there is nothing listed to
    /// take or the walk has not decided. ⛔ `Different` offers a **switch**,
    /// never an update — the person chooses a version that does not descend
    /// from theirs, it is not handed to them as newer.
    pub fn offer(&self) -> Offer {
        let (take, uninstall) = match self {
            Self::NotInstalled => (Some(Take::Install), false),
            Self::Current | Self::Unlisted | Self::Checking { .. } => (None, true),
            Self::Update { .. } => (Some(Take::Update), true),
            Self::Different { .. } => (Some(Take::Switch), true),
        };
        Offer { take, uninstall }
    }
}

/// What [`Standing::offer`] offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub take: Option<Take>,
    pub uninstall: bool,
}

/// The one take press, named for what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    Install,
    Update,
    Switch,
}

/// [`standing`]'s `replaces_of`, over the releases held in this tree.
pub fn held_replaces<'a>(peers: &'a Peers, me: &'a str, publisher: &str, id: &str) -> impl Fn(&Hash) -> Option<Option<Hash>> + 'a {
    let publisher = publisher.to_string();
    let id = id.to_string();
    move |h: &Hash| {
        let rref = crate::domain::apps::foreign::ReleaseRef { publisher: publisher.clone(), id: id.clone(), hash: *h };
        let entity = peers.get_entity(me, &rref.tree_path())?;
        rref.verify(&entity).ok().map(|r| r.replaces)
    }
}

/// ⭐ **Run what the person took, not what the catalog lists now.** Rewrites
/// each installed §2 app's pin to the taken release and returns what the
/// catalog listed for it, by selection key — [`standing`]'s `listed`.
///
/// A deployed-shape app has no release hash and cannot be adopted, so it is
/// left alone. ⚠ An installed app its catalog no longer lists (R11) is not in
/// `launcher.apps` to be rewritten; listing it from the release alone is the
/// next increment.
pub fn pin_taken(
    launcher: &mut crate::domain::apps::launcher::Launcher,
    adoptions: &[Adoption],
) -> std::collections::BTreeMap<String, Hash> {
    use crate::domain::apps::launcher::AppPin;
    let mut listed = std::collections::BTreeMap::new();
    for app in &mut launcher.apps {
        let AppPin::Release(now) = app.pin else { continue };
        if let Some(a) = adoptions.iter().find(|a| a.publisher == app.publisher && a.id == app.id) {
            listed.insert(app.selection_key(), now);
            app.pin = AppPin::Release(a.release);
        }
    }
    listed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::feed::feed_read::Unattributed;

    fn h(b: u8) -> Hash {
        Hash::compute("test/x", &[b])
    }

    #[test]
    fn a_record_round_trips_and_keeps_what_it_does_not_write() {
        let a = Adoption {
            publisher: "2KPub".into(),
            id: "sudoku".into(),
            release: h(1),
            taken_at: Some(7),
            extra: vec![(ciborium::Value::Text("granted".into()), ciborium::Value::Map(vec![]))],
        };
        let back = Adoption::from_entity(&a.to_entity()).unwrap();
        assert_eq!(back, a, "granted, written by another host, survives");
        assert_eq!(a.to_entity().entity_type, ADOPTION_TYPE);
        let wrong = Entity::new("app/feed/follow", vec![0xa0]).unwrap();
        assert_eq!(Adoption::from_entity(&wrong), Err(AdoptionError::NotAnAdoption));
    }

    #[test]
    fn it_lives_at_r12s_key_under_adoptions() {
        let p = adoption_path("2KMe", "2KPub", "sudoku");
        assert_eq!(p, format!("/2KMe/adoptions/{}", crate::domain::apps::identity::state_key_segment("2KPub", "sudoku")));
        assert!(!p.contains("/app/"), "not under app/ — not app-writable, not published");
    }

    /// ⛔ §2.5 [MUST NOT]: an app never writes `adoptions/`. The two tree
    /// writes an app's bridge reaches — its save and its backups — are keyed by
    /// the same R12 segment and must land elsewhere, or an app could rewrite
    /// its own record.
    #[test]
    fn an_apps_own_writes_never_reach_the_adoption_record() {
        use crate::app_paths::{app_backup_path, app_save_path, APP_ID};
        let key = crate::domain::apps::identity::state_key_segment("2KPub", "sudoku");
        let record = adoption_path("2KMe", "2KPub", "sudoku");
        for p in [app_save_path(APP_ID, "2KMe", &key), app_backup_path(APP_ID, "2KMe", &key, 1)] {
            assert!(!p.starts_with(&adoptions_prefix("2KMe")), "{p}");
            assert_ne!(p, record);
        }
    }

    /// ⛔ R13: an unattributed release is not adopted, whatever the caller
    /// believed; an attributed one is, and a re-take keeps `granted`.
    #[test]
    fn adopt_is_gated_on_r13_and_a_rewrite_keeps_the_rest() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let pubr = Peers::new_direct().primary_peer_id().to_string();
        let unsigned = ExchangeDisposition::ListableOnly(Unattributed::NoSignature);
        assert_eq!(adopt(&peers, &me, &pubr, "sudoku", h(1), &unsigned, 1), Err(AdoptRefusal::Unattributed));
        assert!(get(&peers, &me, &pubr, "sudoku").is_none());

        adopt(&peers, &me, &pubr, "sudoku", h(1), &ExchangeDisposition::Attributed, 1).unwrap();
        // Another host wrote a grant beside it.
        let mut rec = get(&peers, &me, &pubr, "sudoku").unwrap();
        rec.extra.push((ciborium::Value::Text("granted".into()), ciborium::Value::Map(vec![])));
        peers.seed_write(&me, adoption_path(&me, &pubr, "sudoku"), rec.to_entity());

        adopt(&peers, &me, &pubr, "sudoku", h(2), &ExchangeDisposition::Attributed, 9).unwrap();
        let after = get(&peers, &me, &pubr, "sudoku").unwrap();
        assert_eq!((after.release, after.taken_at), (h(2), Some(9)));
        assert_eq!(after.extra.len(), 1, "an update never drops the grant");
        assert_eq!(list(&peers, &me).len(), 1);
        remove(&peers, &me, &pubr, "sudoku");
        assert!(list(&peers, &me).is_empty());
    }

    /// ⛔ **B-178, red first**: another host writes a grant beside the record
    /// while this one takes an update. The blind write put back the record as
    /// it had read it, so the update dropped the grant (R6: never dropped).
    #[test]
    fn a_grant_written_while_an_update_is_taken_is_kept() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let pubr = Peers::new_direct().primary_peer_id().to_string();
        adopt(&peers, &me, &pubr, "sudoku", h(1), &ExchangeDisposition::Attributed, 1).unwrap();
        let mut theirs = get(&peers, &me, &pubr, "sudoku").unwrap();
        theirs.extra.push((ciborium::Value::Text("granted".into()), ciborium::Value::Map(vec![])));
        let other = peers.writer_handle_for(&me).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| other.put(path.to_string(), theirs.to_entity()));
        adopt(&peers, &me, &pubr, "sudoku", h(2), &ExchangeDisposition::Attributed, 9).unwrap();
        assert!(raced.fired(), "the adoption's write is not bound to what it read");
        let after = get(&peers, &me, &pubr, "sudoku").unwrap();
        assert_eq!(after.release, h(2), "the update landed");
        assert_eq!(after.extra.len(), 1, "the update dropped a grant written while it was taken");
    }

    /// The launcher runs the taken release; another publisher's same-id app is
    /// not touched (R1).
    #[test]
    fn the_launcher_runs_what_was_taken() {
        use crate::domain::apps::launcher::{AppPin, Launcher, LauncherApp};
        let app = |publisher: &str, pin: Hash| LauncherApp {
            set: "apps",
            id: "x".into(),
            publisher: publisher.into(),
            origin: None,
            name: "X".into(),
            description: String::new(),
            glyph: None,
            icon: None,
            category: None,
            tags: Vec::new(),
            pin: AppPin::Release(pin),
        };
        let mut l = Launcher { apps: vec![app("P", h(3)), app("Q", h(3))], notes: vec![] };
        let taken = Adoption { publisher: "P".into(), id: "x".into(), release: h(1), taken_at: None, extra: vec![] };
        let listed = pin_taken(&mut l, &[taken]);
        assert_eq!(l.apps[0].pin, AppPin::Release(h(1)), "P's x runs the taken release");
        assert_eq!(l.apps[1].pin, AppPin::Release(h(3)), "Q's x is a different app");
        assert_eq!(listed.get(&l.apps[0].selection_key()), Some(&h(3)));
        assert_eq!(listed.len(), 1);
    }

    /// ⭐ §2.5: an update is a release that names the taken one in its
    /// `replaces` chain; anything else is different, not newer.
    #[test]
    fn newer_is_a_chain_back_to_what_you_took_and_anything_else_is_different() {
        let taken = Adoption { publisher: "P".into(), id: "x".into(), release: h(1), taken_at: None, extra: vec![] };
        // h3 replaces h2 replaces h1; h9 replaces nothing; h5 is not held.
        let chain = |x: &Hash| -> Option<Option<Hash>> {
            match *x {
                x if x == h(3) => Some(Some(h(2))),
                x if x == h(2) => Some(Some(h(1))),
                x if x == h(1) => Some(None),
                x if x == h(9) => Some(None),
                x if x == h(7) => Some(Some(h(7))),
                x if x == h(6) => Some(Some(h(5))),
                _ => None,
            }
        };
        assert_eq!(standing(None, Some(h(1)), chain), Standing::NotInstalled);
        assert_eq!(standing(Some(&taken), Some(h(1)), chain), Standing::Current);
        assert_eq!(standing(Some(&taken), Some(h(3)), chain), Standing::Update { listed: h(3) });
        assert_eq!(standing(Some(&taken), Some(h(9)), chain), Standing::Different { listed: h(9) }, "a rollback or a fork");
        assert_eq!(standing(Some(&taken), Some(h(7)), chain), Standing::Different { listed: h(7) }, "a cycle is not a lineage");
        assert_eq!(standing(Some(&taken), Some(h(6)), chain), Standing::Checking { listed: h(6), missing: h(5) });
        assert_eq!(standing(Some(&taken), None, chain), Standing::Unlisted, "R11: unlisted, kept");

        // ⛔ A different release is offered as a switch, never as an update.
        assert_eq!(Standing::Different { listed: h(9) }.offer().take, Some(Take::Switch));
        assert_eq!(Standing::Update { listed: h(3) }.offer().take, Some(Take::Update));
        assert_eq!(Standing::Checking { listed: h(6), missing: h(5) }.offer().take, None, "undecided: nothing offered");
        assert!(!Standing::NotInstalled.offer().uninstall);
    }
}
