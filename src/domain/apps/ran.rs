//! **The apps a person ran** — `B-257` chunk 2 (`DESIGN-2026-12-02-a-…` §4.1).
//!
//! The operator, 2026-12-02: running an app found by browsing or searching
//! *"would be enough of a signal to put it in"* My apps, *"and then if they want
//! to remove it, maybe there's a way to remove from my apps."* So opening an app
//! writes one record here, and the Apps window lists **that app** (never its
//! publisher's whole catalog: `B-79`, looking is not adopting) beside the
//! publishers the deployment registered and the ones the person added.
//!
//! ## What it is NOT
//!
//! - Not §2.5's adoption (`B-81`, *Keep this version*): no release is pinned,
//!   and the app runs the release its catalog lists now.
//! - Not *installed* (APPLICATION Amendment 4): nothing is held. The payload is
//!   fetched when the app is opened, as for every app.
//! - Not [`super::added`]: that watches a publisher's whole catalog.
//!
//! ## Shape
//!
//! [`super::added`]'s shape, one level, keyed by R12's `{id}-{h}`
//! ([`crate::domain::apps::identity::state_key_segment`]): the key is a
//! function of `{publisher, id}` only, so two publishers' apps with one id are
//! two records (R1), and no key changes while the app stays the same app (R12).

use entity_sdk_port::port::HostPeer;
use crate::adapters::entity::port_write::PortWrite;
use crate::adapters::entity::peers::Rewrite;
use crate::app_paths::{self, APP_ID};
use entity_entity::Entity;

/// Entity type of one ran app — host-private.
pub const APP_RAN_TYPE: &str = "app/entity-browser/app-ran"; // i18n-ignore — a type tag

/// One app the person ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub publisher: String,
    pub id: String,
    /// ms since epoch, host clock, of the first run — display only.
    pub first: u64,
}

impl Ran {
    pub fn to_entity(&self) -> Result<Entity, String> {
        let map = vec![
            (ciborium::Value::Text("publisher".into()), ciborium::Value::Text(self.publisher.clone())),
            (ciborium::Value::Text("id".into()), ciborium::Value::Text(self.id.clone())),
            (ciborium::Value::Text("first".into()), ciborium::Value::Integer(self.first.into())),
        ];
        // Canonical (ECF) bytes: re-recording identical content hashes
        // identically (AP43).
        Entity::new(APP_RAN_TYPE, entity_ecf::to_ecf(&ciborium::Value::Map(map))).map_err(|e| format!("app ran: {e}"))
    }

    /// `None` for anything that is not one of ours (AP42).
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        if entity.entity_type != APP_RAN_TYPE {
            return None;
        }
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let map = value.as_map()?;
        let field = |k: &str| map.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v);
        let text = |k: &str| field(k).and_then(|v| v.as_text().map(str::to_string));
        let first = field("first").and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i).ok()).unwrap_or(0);
        Some(Self { publisher: text("publisher")?, id: text("id")?, first })
    }

    /// R12's `{id}-{h}` — the record's key.
    pub fn state_key(&self) -> String {
        crate::domain::apps::identity::state_key_segment(&self.publisher, &self.id)
    }
}

/// Every app this profile ran, sorted by key.
///
/// ⚠ A row whose body does not hash to its own key is skipped — the key is
/// what [`remove`] deletes, so the two must agree.
pub fn list(port: &dyn HostPeer) -> Vec<Ran> {
    let me = &port.peer_id();
    let prefix = app_paths::app_ran_prefix(APP_ID, me);
    let mut out: std::collections::BTreeMap<String, Ran> = std::collections::BTreeMap::new();
    for entry in port.list(&prefix) {
        let Some(key) = entry.path.strip_prefix(&prefix).map(|r| r.trim_start_matches('/')) else { continue };
        if key.is_empty() || key.contains('/') {
            continue;
        }
        let Some(ran) = port.read(&entry.path).entity().and_then(|e| Ran::from_entity(&e)) else { continue };
        if ran.state_key() == key {
            out.insert(key.to_string(), ran);
        }
    }
    out.into_values().collect()
}

/// Whether this profile ran `{publisher, id}`.
pub fn has(ran: &[Ran], publisher: &str, id: &str) -> bool {
    ran.iter().any(|r| r.publisher == publisher && r.id == id)
}

/// Record that the person ran `{publisher, id}`. A create, never a write over
/// a row that is there (`B-184` item 4): the first run's time stands.
pub fn record(port: &dyn HostPeer, publisher: &str, id: &str, now: u64) -> Rewrite {
    let me = &port.peer_id();
    let ran = Ran { publisher: publisher.to_string(), id: id.to_string(), first: now };
    let path = app_paths::app_ran_path(APP_ID, me, &ran.state_key());
    let Ok(entity) = ran.to_entity() else { return Rewrite::Refused };
    port.rewrite(path, move |now| now.is_none().then(|| entity.clone()))
}

/// *Remove from My apps*: the record only. The publisher's bytes are a cache
/// and stay; the person's saves and files are never touched (§2.5's removal
/// table).
pub fn remove(port: &dyn HostPeer, publisher: &str, id: &str) {
    let me = &port.peer_id();
    let key = crate::domain::apps::identity::state_key_segment(publisher, id);
    port.seed_remove(app_paths::app_ran_path(APP_ID, me, &key));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;

    #[tokio::test]
    async fn record_list_remove_round_trip_and_the_first_run_stands() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        assert!(list(&peers.folder_peer(&me)).is_empty());
        assert!(matches!(record(&peers.folder_peer(&me), "2KPubA", "chess", 7), Rewrite::Wrote | Rewrite::Sent));
        assert_eq!(record(&peers.folder_peer(&me), "2KPubA", "chess", 9), Rewrite::Left, "a second run writes nothing");
        // R1: the same id from another publisher is another app.
        record(&peers.folder_peer(&me), "2KPubB", "chess", 11);
        let ran = list(&peers.folder_peer(&me));
        assert_eq!(ran.len(), 2, "{ran:?}");
        assert!(has(&ran, "2KPubA", "chess") && has(&ran, "2KPubB", "chess"));
        assert_eq!(ran.iter().find(|r| r.publisher == "2KPubA").map(|r| r.first), Some(7), "the first run's time stands");
        remove(&peers.folder_peer(&me), "2KPubA", "chess");
        let ran = list(&peers.folder_peer(&me));
        assert!(!has(&ran, "2KPubA", "chess") && has(&ran, "2KPubB", "chess"), "remove takes one app: {ran:?}");
    }

    /// A row filed under another app's key is not believed — beside a row
    /// under its own key, so an empty list cannot be a write that never landed.
    #[tokio::test]
    async fn a_row_under_the_wrong_key_is_skipped() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let liar = Ran { publisher: "2KPubA".into(), id: "chess".into(), first: 1 }.to_entity().unwrap();
        peers.seed_write(&me, app_paths::app_ran_path(APP_ID, &me, "war-0000000000000000"), liar);
        let honest = Ran { publisher: "2KPubA".into(), id: "go".into(), first: 1 };
        peers.seed_write(&me, app_paths::app_ran_path(APP_ID, &me, &honest.state_key()), honest.to_entity().unwrap());
        assert_eq!(list(&peers.folder_peer(&me)), vec![honest]);
    }

    #[test]
    fn a_row_of_another_type_is_not_a_run() {
        let e = Entity::new("app/entity-browser/app-source", vec![0xa0]).unwrap();
        assert_eq!(Ran::from_entity(&e), None);
    }
}
