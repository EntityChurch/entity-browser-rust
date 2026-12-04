//! ⭐ **A spawned task's result, handed to the next frame** — the shape of
//! `EntityApp`'s spawned-task queues (`PLAN-2026-11-20-a` P6).
//!
//! Not every push-then-drain queue in the crate is on it yet: the DOM's action
//! sink (`Rc<RefCell<Vec<Action>>>` in `dom/util.rs`, `dom/mod.rs` and two
//! windows; `Arc<Mutex<Vec<Action>>>` in `views/shell/model.rs`) is the same
//! shape and the next candidate. ⚠ `views::files::Inbox` is a different type
//! (one picked file awaiting its read), not this one.
//!
//! A `spawn_local` task cannot hold `&mut EntityApp` across an `.await`, so it
//! pushes what it learned into an [`Inbox`] and the frame loop drains it under
//! `&mut self`. Three queues did this with two disciplines: `Arc<Mutex<Vec<_>>>`
//! for backend-peer registrations, `Rc<RefCell<Vec<_>>>` for SDK attachments and
//! `frontend-idb` peers (the 11-14 review, §6).
//!
//! **Single-threaded, so `Rc<RefCell>`.** `MODEL-BROWSER-WASM-RUNTIME` invariant 12:
//! no cross-origin isolation, so no `SharedArrayBuffer` and no WASM threads; every
//! one of these tasks is a `spawn_local` on the main thread, which needs no
//! `Send`. The `Mutex` bought nothing but a `lock()` result to handle.
//!
//! [`drain`](Inbox::drain) takes the whole batch out before the caller iterates,
//! so a push made while processing it (a registration put back to retry next
//! frame) lands in the next batch rather than re-borrowing the cell.
//!
//! The two pieces of state a task updates in place rather than queues — the
//! system backend's connect state and `maintained_peers`, both in
//! `app/connectivity.rs` — are `Rc<RefCell>` for the same reason (plan §3b Q2).

use std::cell::RefCell;
use std::rc::Rc;

/// A queue a spawned task pushes into and the frame drains. Clones share it.
pub struct Inbox<T>(Rc<RefCell<Vec<T>>>);

impl<T> Clone for Inbox<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Default for Inbox<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Vec::new())))
    }
}

impl<T> Inbox<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, item: T) {
        self.0.borrow_mut().push(item);
    }

    pub fn extend(&self, items: impl IntoIterator<Item = T>) {
        self.0.borrow_mut().extend(items);
    }

    /// Everything pushed since the last drain, oldest first; the inbox is empty
    /// after it, and nothing stays borrowed.
    pub fn drain(&self) -> Vec<T> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::Inbox;

    #[test]
    fn a_drain_takes_everything_in_order_and_leaves_it_empty() {
        let inbox = Inbox::new();
        inbox.push(1);
        inbox.extend([2, 3]);
        assert_eq!(inbox.drain(), vec![1, 2, 3]);
        assert!(inbox.drain().is_empty());
    }

    #[test]
    fn a_clone_is_the_same_inbox() {
        let inbox = Inbox::new();
        let task_side = inbox.clone();
        task_side.push("from the task");
        assert_eq!(inbox.drain(), vec!["from the task"]);
    }

    /// The retry shape (`adopt_backend_rendezvous` puts a registration back when
    /// the registry is not read yet): a push made while a drained batch is being
    /// processed does not panic on a held borrow, and lands in the NEXT batch.
    #[test]
    fn a_push_while_processing_a_batch_lands_in_the_next_one() {
        let inbox = Inbox::new();
        inbox.extend(["a", "b"]);
        for item in inbox.drain() {
            if item == "b" {
                inbox.push("b again");
            }
        }
        assert_eq!(inbox.drain(), vec!["b again"]);
    }
}
