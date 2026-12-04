//! ⭐⭐ **A window's state in the tree, typed — the safe shape as the default one** (`PLAN-2026-11-20-a`
//! §5c, *for a new window*: "no typed state wrapper: each window writes its own
//! `from_entity`/`to_entity` and its own read-modify-write").
//!
//! A window that keeps its state at one tree path names a [`StateRecord`] and holds a
//! [`WindowState`]. What the wrapper does, so the window does not do it by hand:
//!
//! - **Render reads** ([`WindowState::read`]) check the entity's type before decoding it (AP42: another
//!   window type's state in a reused slot is *no state*, never a decoded default).
//! - **Every write is a read-modify-write over [`Peers::rewrite`]** ([`WindowState::update`]): a held,
//!   not-yet-read body writes nothing (`NotYet`, AP96), the write binds on the hash read (`B-178`), and
//!   a record of ours that no longer decodes is **left**, never overwritten with a default.
//! - **No seeding is needed**: an update starts from the default when nothing is bound, so there is no
//!   `get_entity` miss followed by a write of a default.
//! - **Watching** ([`WindowState::watch`]) subscribes the one path, so a write repaints.
//!
//! The tree is the state (`AGENTS.md`: state lives in the tree, not in struct fields): a window built on
//! this holds a `WindowState`, its `window_id` and its `peer_id`, and nothing else of its own.
//! `make new-window NAME=` writes one.
//!
//! **What it does not cover, stated:** a window that keeps a session cache in memory and corrects it
//! from the durable tree (`window_hydration::durable_hydration_job`, e.g. the Query Console) — that is
//! a second shape with its own machinery, and this wrapper does not replace it.

use std::marker::PhantomData;

use entity_entity::Entity;

use crate::adapters::entity::peers::{Peers, Rewrite};
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::windowing::window::WindowId;

/// A window's persisted state: its entity type and its codec.
pub trait StateRecord: Default + Sized + 'static {
    /// The AP42 discriminator: an `app/state/…` type unique to this window's state.
    const ENTITY_TYPE: &'static str;
    /// Encode. Every field the person can affect is in it.
    fn to_entity(&self) -> Entity;
    /// Decode an entity already known to be [`ENTITY_TYPE`](Self::ENTITY_TYPE). `None` = ours, but it
    /// does not decode (a newer build's shape, or damage): the wrapper reads it as no state and never
    /// writes over it.
    fn from_entity(entity: &Entity) -> Option<Self>;
}

/// One state record at one path on one peer.
#[derive(Debug, Clone)]
pub struct WindowState<T: StateRecord> {
    peer_id: String,
    path: String,
    _record: PhantomData<fn() -> T>,
}

impl<T: StateRecord> WindowState<T> {
    /// This window instance's own state (`app_paths::window_state_path`), removed when it closes.
    pub fn for_window(peer_id: &str, window_id: WindowId) -> Self {
        Self::at(peer_id, crate::app_paths::window_state_path(crate::app_paths::APP_ID, peer_id, window_id))
    }

    /// State at a fully qualified `path`.
    pub fn at(peer_id: &str, path: String) -> Self {
        Self { peer_id: peer_id.to_string(), path, _record: PhantomData }
    }

    #[cfg(test)] // the gates seed and inspect the path; a window reads and writes through the wrapper
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Subscribe `watch` to this path, so a write marks the window dirty.
    pub fn watch(&self, peers: &Peers, watch: &mut WindowWatch) {
        peers.watch_prefix(watch, &self.peer_id, self.path.clone());
    }

    /// **For render only.** `None` = nothing here yet, still loading, another type's entity, or ours
    /// undecodable; a render shows the default or a loading state, and the subscription repaints.
    pub fn read(&self, peers: &Peers) -> Option<T> {
        peers.get_entity(&self.peer_id, &self.path).as_ref().and_then(decode::<T>)
    }

    /// [`read`](Self::read), or the default.
    pub fn read_or_default(&self, peers: &Peers) -> T {
        self.read(peers).unwrap_or_default()
    }

    /// ⭐ **Change the state**: `change` is applied to what is in the tree now (the default if nothing,
    /// or another window type's leftover, is there) and the result written bound to what was read.
    /// A state still being read is read awaited first ([`Peers::rewrite_act`]): the change is never
    /// dropped, and never applied to a read that did not happen. `Refused` wrote nothing.
    pub fn update(&self, peers: &Peers, change: impl Fn(&mut T) + 'static) -> Rewrite {
        peers.rewrite_act(&self.peer_id, self.path.clone(), move |now| {
            let mut state = match now {
                None => T::default(),
                Some(e) if e.entity_type != T::ENTITY_TYPE => T::default(),
                // Ours, and it does not decode: leave it rather than replace it with a default.
                Some(e) => T::from_entity(e)?,
            };
            change(&mut state);
            Some(state.to_entity())
        })
    }
}

fn decode<T: StateRecord>(entity: &Entity) -> Option<T> {
    (entity.entity_type == T::ENTITY_TYPE).then(|| T::from_entity(entity)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default, Clone, PartialEq)]
    struct Count {
        n: u64,
    }

    impl StateRecord for Count {
        const ENTITY_TYPE: &'static str = "app/state/test-count";
        fn to_entity(&self) -> Entity {
            let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
                entity_ecf::text("n"),
                entity_ecf::uinteger(self.n),
            )]));
            Entity::new(Self::ENTITY_TYPE, data).unwrap()
        }
        fn from_entity(entity: &Entity) -> Option<Self> {
            let value: entity_ecf::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
            let n = value.as_map()?.iter().find(|(k, _)| k.as_text() == Some("n"))?.1.as_integer()?;
            let n = u64::try_from(n).ok()?;
            Some(Count { n })
        }
    }

    async fn settle(f: impl Fn() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn an_update_starts_from_the_default_and_reads_back() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let state = WindowState::<Count>::for_window(&me, 7);
        assert_eq!(state.read(&peers), None);
        state.update(&peers, |c| c.n += 1);
        settle(|| state.read(&peers).is_some()).await;
        state.update(&peers, |c| c.n += 1);
        settle(|| state.read(&peers) == Some(Count { n: 2 })).await;
        assert_eq!(state.read(&peers), Some(Count { n: 2 }));
    }

    /// AP42: another window type's state in a reused slot is no state to render, and an update
    /// replaces it rather than decoding it.
    #[tokio::test]
    async fn another_types_entity_is_no_state() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let state = WindowState::<Count>::for_window(&me, 8);
        let other = Entity::new("app/state/someone-else", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        peers.seed_write(&me, state.path().to_string(), other);
        settle(|| peers.get_entity(&me, state.path()).is_some()).await;
        assert_eq!(state.read(&peers), None, "another type's entity rendered as ours");
        state.update(&peers, |c| c.n = 5);
        settle(|| state.read(&peers).is_some()).await;
        assert_eq!(state.read(&peers), Some(Count { n: 5 }));
    }

    /// Ours, undecodable: an update leaves it rather than writing a default over it.
    ///
    /// Falsify: make `update`'s third arm `T::from_entity(e).unwrap_or_default()`; the record is
    /// replaced.
    #[tokio::test]
    async fn an_undecodable_record_of_ours_is_left() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let state = WindowState::<Count>::for_window(&me, 9);
        let damaged = Entity::new(Count::ENTITY_TYPE, entity_ecf::to_ecf(&entity_ecf::text("not a map"))).unwrap();
        let hash = damaged.content_hash;
        peers.seed_write(&me, state.path().to_string(), damaged);
        settle(|| peers.get_entity(&me, state.path()).is_some()).await;
        assert!(matches!(state.update(&peers, |c| c.n = 1), Rewrite::Left));
        assert_eq!(peers.get_entity(&me, state.path()).map(|e| e.content_hash), Some(hash), "a record of ours was overwritten");
    }

    /// A held body not read yet is never written over from a default (AP96): the update is read
    /// awaited first and applied to what it reads (`Rewrite::Sent`, in flight), never dropped.
    #[tokio::test]
    async fn a_held_record_is_not_written_over() {
        let store = std::sync::Arc::new(crate::adapters::entity::writer_handle::tests::WaitsOnceStore::default());
        let (peers, me) = Peers::new_direct_over_store(store.clone());
        let state = WindowState::<Count>::for_window(&me, 10);
        let held = Count { n: 41 }.to_entity();
        let hash = held.content_hash;
        store.keep_on_medium(hash);
        peers.seed_write(&me, state.path().to_string(), held);
        assert!(matches!(state.update(&peers, |c| c.n += 1), Rewrite::Sent));
        assert_eq!(peers.entity_hash(&me, state.path()), Some(hash), "a default went over the held record");
    }
}
