//! The shell's own choices — the durable record of **which palette groups you
//! expanded, which peer new windows open on, and the name registry you pinned**
//! (`B-265`, D29).
//!
//! # The defect this closes
//!
//! The ledger (`REFERENCE-WHERE-STATE-LIVES`) found three choices a person
//! makes in the shell itself held outside the tree: the palette's open groups
//! and the spawn peer were `DomRenderer` fields, gone on every reload, and the
//! registry pin lived in `localStorage` only, so it survived a reload but not a
//! move to another machine — which is the operator's stated goal (*"transfer my
//! workspace over"*).
//!
//! # What this is
//!
//! One entity, `app/entity-browser/shell-choices`, at `workspace/shell-choices`
//! on the **primary** peer, beside the window layout:
//!
//! ```text
//! groups        { key: bool }      every palette group, open or closed
//! spawn_peer    text               the peer you picked for new windows; "" = the default
//! registry_pin  { peer, origin } | null   the registry you pinned; null = none
//! ```
//!
//! **Kept the layout's way** (`window_layout`): read once at boot, adopted in
//! phase 2, written by a byte witness every frame so no click handler has to
//! remember to save (AP44), and never written over a read that did not answer.
//! Unlike the layout it does not follow *Restore windows*: these are not about
//! windows, and a fresh slate of windows is not a fresh slate of the shell.
//!
//! **The pin keeps its `localStorage` mirror** for the reason it has one — the
//! shell resolves names with no config handle, and the first paint is before
//! this record is read (`session_config::user_registry_pin`). The record is the
//! authority once read: a pin made on another machine arrives here, and an
//! unpin there unpins here. A profile with no record yet keeps the mirror's pin,
//! and the first frame writes it into the tree.

use crate::adapters::entity::peers::Peers;
use entity_ecf::Value;
use entity_entity::Entity;

pub const CHOICES_TYPE: &str = "app/entity-browser/shell-choices";

const KEY_GROUPS: &str = "groups";
const KEY_SPAWN_PEER: &str = "spawn_peer";
const KEY_REGISTRY_PIN: &str = "registry_pin";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellChoices {
    /// Palette groups by `WindowCategory::key`, open or closed, sorted by key.
    pub groups: Vec<(String, bool)>,
    /// The peer chosen for peer-scoped windows; empty for the default.
    pub spawn_peer: String,
    pub registry_pin: Option<crate::base::deployment::RegistryPin>,
}

impl ShellChoices {
    pub fn to_entity(&self) -> Entity {
        let mut groups = self.groups.clone();
        groups.sort();
        let groups = groups.into_iter().map(|(k, open)| (Value::Text(k), Value::Bool(open))).collect();
        let pin = match &self.registry_pin {
            Some(p) => Value::Map(vec![
                (Value::Text("peer".into()), Value::Text(p.peer_id.clone())),
                (Value::Text("origin".into()), Value::Text(p.origin.clone())),
            ]),
            None => Value::Null,
        };
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text(KEY_GROUPS.into()), Value::Map(groups)),
            (Value::Text(KEY_SPAWN_PEER.into()), Value::Text(self.spawn_peer.clone())),
            (Value::Text(KEY_REGISTRY_PIN.into()), pin),
        ]));
        Entity::new(CHOICES_TYPE, data).expect("shell choices entity is well-formed")
    }

    /// Decode, `None` for anything we cannot vouch for. Unknown keys are
    /// ignored; a missing field is its default.
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        if entity.entity_type != CHOICES_TYPE {
            return None;
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let mut out = ShellChoices::default();
        for (k, v) in value.as_map()? {
            match k.as_text() {
                Some(KEY_GROUPS) => {
                    for (g, open) in v.as_map()? {
                        out.groups.push((g.as_text()?.to_string(), open.as_bool()?));
                    }
                }
                Some(KEY_SPAWN_PEER) => out.spawn_peer = v.as_text()?.to_string(),
                Some(KEY_REGISTRY_PIN) => {
                    out.registry_pin = match v {
                        Value::Null => None,
                        Value::Map(m) => {
                            let field = |name: &str| {
                                m.iter().find(|(k, _)| k.as_text() == Some(name)).and_then(|(_, v)| v.as_text()).map(str::trim)
                            };
                            // A pin with no peer id is dropped, never completed
                            // from the origin (`user_registry_pin`'s rule).
                            let peer = field("peer").filter(|p| !p.is_empty())?;
                            Some(crate::base::deployment::RegistryPin {
                                peer_id: peer.to_string(),
                                origin: field("origin").unwrap_or("").to_string(),
                            })
                        }
                        _ => return None,
                    }
                }
                _ => {}
            }
        }
        out.groups.sort();
        Some(out)
    }
}

/// What the boot read found. `None` = the read did not answer: adopt nothing,
/// write nothing this session. `Some(None)` = no record (or one we cannot
/// vouch for, which this session's own replaces).
pub type BootRead = Option<Option<ShellChoices>>;

/// Read the record at boot. Reports its own line (D13), whatever happened.
pub async fn resolve_at_boot(peers: &Peers, peer_id: &str, app_id: &str) -> BootRead {
    let path = crate::app_paths::shell_choices_path(app_id, peer_id);
    let read = match peers.get_entity_async(peer_id, &path).await {
        Ok(Some(entity)) => {
            let decoded = ShellChoices::from_entity(&entity);
            if decoded.is_none() {
                tracing::warn!(path = %path, entity_type = %entity.entity_type, "shell choices are present but undecodable — this session's replace them");
            }
            Some(decoded)
        }
        Ok(None) => Some(None),
        Err(e) => {
            tracing::warn!(path = %path, error = %e, "shell choices read failed — not adopting them, and not writing over them");
            None
        }
    };
    tracing::info!(
        path = %path,
        answered = read.is_some(),
        found = read.as_ref().is_some_and(Option::is_some),
        "shell choices: boot read"
    );
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_field_and_ignores_unknown_keys() {
        let c = ShellChoices {
            groups: vec![("apps".into(), false), ("developer".into(), true)],
            spawn_peer: "PEER_B".into(),
            registry_pin: Some(crate::base::deployment::RegistryPin { peer_id: "REG".into(), origin: "https://r.example".into() }),
        };
        assert_eq!(ShellChoices::from_entity(&c.to_entity()), Some(c.clone()));
        let none = ShellChoices { registry_pin: None, ..c };
        assert_eq!(ShellChoices::from_entity(&none.to_entity()), Some(none));

        let later = entity_ecf::to_ecf(&Value::Map(vec![
            (Value::Text(KEY_SPAWN_PEER.into()), Value::Text("P".into())),
            (Value::Text("a_later_field".into()), Value::Integer(3.into())),
        ]));
        let got = ShellChoices::from_entity(&Entity::new(CHOICES_TYPE, later).unwrap()).unwrap();
        assert_eq!(got.spawn_peer, "P");
        assert!(got.groups.is_empty() && got.registry_pin.is_none());
    }

    #[test]
    fn refuses_another_type_and_a_pin_with_no_peer() {
        let c = ShellChoices::default().to_entity();
        assert!(ShellChoices::from_entity(&Entity::new("app/entity-browser/window-layout", c.data).unwrap()).is_none());
        let bad = entity_ecf::to_ecf(&Value::Map(vec![(
            Value::Text(KEY_REGISTRY_PIN.into()),
            Value::Map(vec![(Value::Text("origin".into()), Value::Text("https://x".into()))]),
        )]));
        assert!(ShellChoices::from_entity(&Entity::new(CHOICES_TYPE, bad).unwrap()).is_none());
    }
}
