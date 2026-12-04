//! **Which conversation a Chat window has open** — durable, so a reload brings
//! the window back on it (`B-266`, D29). The model's own doc always said this
//! *belongs in the tree*; nothing wrote it until 12-03 (f).
//!
//! One field: the peer the window talks to, empty for the picker. The
//! conversation id is derived from it (`wellknown_one_to_one_id`), so storing
//! it too would be a second answer to the same question.

use entity_entity::Entity;

pub const STATE_TYPE: &str = "app/state/chat_view";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatViewState {
    /// The other participant of the 1:1 this window is bound to; empty when
    /// it shows the picker.
    pub with: String,
}

impl ChatViewState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(entity.data.as_slice()) else {
            return Self::default();
        };
        let mut out = Self::default();
        for (k, v) in value.as_map().into_iter().flatten() {
            if let (Some("with"), Some(text)) = (k.as_text(), v.as_text()) {
                out.with = text.to_string();
            }
        }
        out
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "with" => entity_ecf::text(&self.with)
        });
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_another_windows_state() {
        let s = ChatViewState { with: "PEER_B".into() };
        assert_eq!(ChatViewState::from_entity(&s.to_entity()), s);
        let foreign = Entity::new("app/state/access_log_view", s.to_entity().data).unwrap();
        assert_eq!(ChatViewState::from_entity(&foreign), ChatViewState::default());
    }
}
