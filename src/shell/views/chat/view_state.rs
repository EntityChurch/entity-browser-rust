//! **Which conversation a Chat window has open** — durable, so a reload brings
//! the window back on it (`B-266`, D29). The model's own doc always said this
//! *belongs in the tree*; nothing wrote it until 12-03 (f).
//!
//! Two fields, at most one of them set: the peer of a 1:1 (`with`; its
//! conversation id is derived from it, `wellknown_one_to_one_id`, so storing it
//! too would be a second answer to the same question), or the id of a room this
//! peer holds (`room`, `B-415`; its roster and title are the genesis held at
//! `entity_sdk_chat::room::genesis_path`). Both empty: the picker.

use entity_entity::Entity;

pub const STATE_TYPE: &str = "app/state/chat_view";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatViewState {
    /// The other participant of the 1:1 this window is bound to; empty when
    /// it shows the picker.
    pub with: String,
    /// The conversation id of the room this window is bound to; empty when it
    /// is on a 1:1 or the picker.
    pub room: String,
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
            match (k.as_text(), v.as_text()) {
                (Some("with"), Some(text)) => out.with = text.to_string(),
                (Some("room"), Some(text)) => out.room = text.to_string(),
                _ => {}
            }
        }
        out
    }

    pub fn to_entity(&self) -> Entity {
        // `room` only when set, so a 1:1's stored state keeps the bytes it always had.
        let data = if self.room.is_empty() {
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "with" => entity_ecf::text(&self.with)
            })
        } else {
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "room" => entity_ecf::text(&self.room),
                "with" => entity_ecf::text(&self.with)
            })
        };
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_another_windows_state() {
        let s = ChatViewState { with: "PEER_B".into(), room: String::new() };
        assert_eq!(ChatViewState::from_entity(&s.to_entity()), s);
        let r = ChatViewState { with: String::new(), room: "ROOM_ID".into() };
        assert_eq!(ChatViewState::from_entity(&r.to_entity()), r);
        let foreign = Entity::new("app/state/access_log_view", s.to_entity().data).unwrap();
        assert_eq!(ChatViewState::from_entity(&foreign), ChatViewState::default());
    }
}
