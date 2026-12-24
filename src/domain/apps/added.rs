//! **The publishers a person added to their own Apps list** — `B-133`,
//! `APP-CONVENTION-APPLICATION` §2.6's *sources*.
//!
//! The operator, 2026-11-12: *"similar to the way sites work, there will be
//! some preloaded/setup for a particular domain and then they can browse
//! registry and add others but we'll still want the unified views."* The
//! preloaded half is the deployment's origins ([`crate::domain::apps::sources`]'s
//! estate); this is the other half — **a record the person wrote by pressing
//! *Add*.**
//!
//! ## ⛔ Why a record, and not the route mark
//!
//! A `user`-marked origin row says *where* a publisher is — the person looked
//! the name up. `B-79` decided, rightly, that looking up must not enlist a
//! stranger's whole catalog, and `B-133`'s first defect was the same mark
//! misread from the other side. **Adding is a second act**, so it has its own
//! record, and nothing but the *Add* press writes it.
//!
//! ## What it is NOT
//!
//! Not §2.5's adoption record (`B-81`): that pins **one release** of **one
//! app** a person took, at the convention's pinned `adoptions/{id}-{h}`. A
//! source is *a publisher whose catalog I watch* — no hash, no grant.
//!
//! ## Shape
//!
//! `feed_follows`' shape: one level, keyed by the publisher's peer id, one
//! entity per row, app-scoped, read per call (AP41) and subscribed by the
//! window so a write marks it dirty. `via` is the name the person looked up,
//! display only — the same slot §2.4 gives a follow.

use entity_sdk_port::port::HostPeer;
use crate::adapters::entity::port_write::PortWrite;
use crate::app_paths::{self, APP_ID};
use crate::adapters::entity::peers::Rewrite;
use entity_entity::Entity;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::writer_handle::WriterExt;

/// Entity type of one added publisher — host-private (§2.6).
pub const APP_SOURCE_TYPE: &str = "app/entity-browser/app-source"; // i18n-ignore — a type tag

/// One added publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedSource {
    pub publisher: String,
    /// ms since epoch, host clock — display only.
    pub since: u64,
    /// The name the person looked up to get here, if any — display only.
    pub via: Option<String>,
}

impl AddedSource {
    pub fn to_entity(&self) -> Result<Entity, String> {
        let mut map = vec![
            (ciborium::Value::Text("publisher".into()), ciborium::Value::Text(self.publisher.clone())),
            (ciborium::Value::Text("since".into()), ciborium::Value::Integer(self.since.into())),
        ];
        if let Some(via) = &self.via {
            map.push((ciborium::Value::Text("via".into()), ciborium::Value::Text(via.clone())));
        }
        // Canonical (ECF) bytes, as every record here: re-adding identical
        // content must hash identically (AP43).
        Entity::new(APP_SOURCE_TYPE, entity_ecf::to_ecf(&ciborium::Value::Map(map))).map_err(|e| format!("app source: {e}"))
    }

    /// `None` for anything that is not one of ours — the tree is a universal
    /// namespace, so the type is checked first (AP42).
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        if entity.entity_type != APP_SOURCE_TYPE {
            return None;
        }
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let map = value.as_map()?;
        let text = |k: &str| map.iter().find(|(key, _)| key.as_text() == Some(k)).and_then(|(_, v)| v.as_text().map(str::to_string));
        let since = map
            .iter()
            .find(|(key, _)| key.as_text() == Some("since"))
            .and_then(|(_, v)| v.as_integer())
            .and_then(|i| u64::try_from(i).ok())
            .unwrap_or(0);
        Some(Self { publisher: text("publisher")?, since, via: text("via") })
    }
}

/// Every publisher this profile added, sorted by peer id.
///
/// ⚠ The row's KEY is the publisher, and a row whose body names somebody else
/// is skipped — the key is what [`remove`] deletes, so the two must agree.
pub fn list(port: &dyn HostPeer) -> Vec<AddedSource> {
    let me = &port.peer_id();
    let prefix = app_paths::app_sources_prefix(APP_ID, me);
    let mut out: std::collections::BTreeMap<String, AddedSource> = std::collections::BTreeMap::new();
    for entry in port.list(&prefix) {
        let Some(key) = entry.path.strip_prefix(&prefix).map(|r| r.trim_start_matches('/')) else { continue };
        if key.is_empty() || key.contains('/') {
            continue;
        }
        let Some(source) = port.read(&entry.path).entity().and_then(|e| AddedSource::from_entity(&e)) else { continue };
        if source.publisher == key {
            out.insert(key.to_string(), source);
        }
    }
    out.into_values().collect()
}

/// [`list`] as the set [`crate::domain::apps::sources::sources_for_added`] reads.
pub fn set(port: &dyn HostPeer) -> crate::domain::apps::sources::Added {
    list(port).into_iter().map(|s| s.publisher).collect()
}

/// What [`add`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    Added,
    /// Already in the list — nothing written, so the first `since`/`via` stand.
    AlreadyAdded,
    /// The path is held and not read yet: nothing written; press again.
    NotYet,
    /// The path could not be read or the write was refused (logged).
    Refused,
    /// This profile's own apps are always in its list.
    ThatIsYou,
    NotAPeerId,
}

/// Add `publisher` to this profile's Apps list.
pub fn add(port: &dyn HostPeer, publisher: &str, since: u64, via: Option<&str>) -> AddOutcome {
    let me = &port.peer_id();
    let publisher = publisher.trim();
    if publisher.is_empty() || publisher.contains('/') {
        return AddOutcome::NotAPeerId;
    }
    if publisher == me {
        return AddOutcome::ThatIsYou;
    }
    let path = app_paths::app_source_path(APP_ID, me, publisher);
    let source = AddedSource { publisher: publisher.to_string(), since, via: via.map(str::to_string).filter(|v| !v.is_empty()) };
    let Ok(entity) = source.to_entity() else { return AddOutcome::NotAPeerId };
    // ⛔ A create, never a presence check then a write (`B-184` item 4): a row
    // that lands here between the two keeps its own `since`/`via`. ⚠ Bound: a
    // remove still being kept reads as *added*, and then lands.
    match port.rewrite(path, move |now| now.is_none().then(|| entity.clone())) {
        Rewrite::Wrote | Rewrite::Sent => AddOutcome::Added,
        Rewrite::Left => AddOutcome::AlreadyAdded,
        Rewrite::NotYet => AddOutcome::NotYet,
        Rewrite::Refused => AddOutcome::Refused,
    }
}

/// Take `publisher` out of this profile's Apps list. Their cached catalog is
/// the publisher's bytes and is left where it is (§2.5's removal table: a
/// cache); nothing of the person's is touched.
pub fn remove(port: &dyn HostPeer, publisher: &str) {
    let me = &port.peer_id();
    port.seed_remove(app_paths::app_source_path(APP_ID, me, publisher.trim()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;

    /// ⛔ `B-184` item 4: **an add never writes over a row that landed
    /// meanwhile.** It was `has_entity` then a blind `seed_write`: the same
    /// publisher added from another surface in between lost its `since`/`via`.
    #[test]
    fn an_add_never_writes_over_a_row_that_landed_meanwhile() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let theirs = AddedSource { publisher: "2KPubA".into(), since: 1, via: Some("theirs.example".into()) };
        let landed = theirs.to_entity().unwrap();
        let other = peers.writer_handle_for(&me).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| other.put_detached(path.to_string(), landed));

        let outcome = add(&peers.folder_peer(&me), "2KPubA", 7, Some("games.example"));

        assert!(raced.fired(), "adding is not bound to what it read (a presence check, then a blind write)");
        assert_eq!(outcome, AddOutcome::AlreadyAdded, "the row that landed meanwhile is the add");
        assert_eq!(list(&peers.folder_peer(&me)), vec![theirs], "the row that landed meanwhile was written over");
    }

    #[test]
    fn add_list_remove_round_trip() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        assert!(list(&peers.folder_peer(&me)).is_empty());
        assert_eq!(add(&peers.folder_peer(&me), "2KPubA", 7, Some("games.example")), AddOutcome::Added);
        assert_eq!(add(&peers.folder_peer(&me), "2KPubA", 9, None), AddOutcome::AlreadyAdded);
        assert_eq!(add(&peers.folder_peer(&me), &me, 9, None), AddOutcome::ThatIsYou);
        assert_eq!(add(&peers.folder_peer(&me), "", 9, None), AddOutcome::NotAPeerId);
        assert_eq!(
            list(&peers.folder_peer(&me)),
            vec![AddedSource { publisher: "2KPubA".into(), since: 7, via: Some("games.example".into()) }],
            "the first add's since/via stand"
        );
        assert!(set(&peers.folder_peer(&me)).contains("2KPubA"));
        remove(&peers.folder_peer(&me), "2KPubA");
        assert!(list(&peers.folder_peer(&me)).is_empty());
    }

    /// The estate reads the record: an added publisher whose only route is a
    /// lookup is in the list; one merely looked up is not.
    #[test]
    fn the_estate_reads_the_record() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        crate::domain::content_site::origins::set_origin(&peers, &me, "2KLooked", "https://looked.example");
        crate::domain::content_site::origins::set_origin(&peers, &me, "2KAddedPub", "https://added.example");
        add(&peers.folder_peer(&me), "2KAddedPub", 1, None);
        let rows = crate::domain::content_site::origins::list_origins_marked(&peers, &me);
        let estate = crate::domain::apps::sources::sources_for_added(&rows, &me, &crate::domain::apps::sources::AppScope::Estate, &set(&peers.folder_peer(&me)), &[]);
        let listed: Vec<&str> = estate.iter().map(|(p, _)| p.as_str()).collect();
        assert!(
            estate.contains(&("2KAddedPub".to_string(), Some("https://added.example".to_string()))),
            "listed AND fetched from its address, not merely held: {estate:?}"
        );
        assert!(!listed.contains(&"2KLooked"), "looking up is not adding: {listed:?}");
    }

    #[test]
    fn a_row_of_another_type_is_not_a_source() {
        let e = Entity::new("app/feed/follow", vec![0xa0]).unwrap();
        assert_eq!(AddedSource::from_entity(&e), None);
    }
}
