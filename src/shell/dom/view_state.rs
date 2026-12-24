//! **What a person opened on screen, held per window** (`B-270`, 12-06 review).
//!
//! A redraw in place makes every element match its render. So state a click
//! wrote straight onto an element — a menu's open class, a panel's `display`, a
//! list revealed past its first page — is undone by the next redraw, and that
//! comes whether the person did anything or not: a peer's reachability, a read
//! landing, a locale switch. Teardown undid it too. Here is where it lives
//! instead, beside `drafts`: the click writes it, the render reads it back.
//!
//! **Its life is the place the window shows**
//! ([`crate::shell::windowing::window::WindowView::scroll_scope`]): the renderer
//! clears it when the scope moves, so a menu open on one page is closed on the
//! next, the way a rebuild on navigation left it. A window with one scope keeps
//! it until the window closes.
//!
//! Not for what the model owns (a selection, a filter the window acts on), and
//! not for typing — that is `drafts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// One window's view state. A cheap handle; clones share it.
#[derive(Clone, Default)]
pub struct ViewState(Rc<RefCell<HashMap<String, String>>>);

impl ViewState {
    /// Is `key` open.
    pub fn is_open(&self, key: &str) -> bool {
        self.0.borrow().contains_key(key)
    }

    /// Open or close `key`.
    pub fn set_open(&self, key: &str, open: bool) {
        self.set(key, open.then(String::new));
    }

    /// Flip `key`, and say whether it is open now.
    pub fn flip(&self, key: &str) -> bool {
        let open = !self.is_open(key);
        self.set_open(key, open);
        open
    }

    /// A value held under `key` (a count revealed, a message shown).
    pub fn get(&self, key: &str) -> Option<String> {
        self.0.borrow().get(key).cloned()
    }

    /// Hold `value` under `key`, or forget it.
    pub fn set(&self, key: &str, value: Option<String>) {
        let mut map = self.0.borrow_mut();
        match value {
            Some(v) => {
                map.insert(key.to_string(), v);
            }
            None => {
                map.remove(key);
            }
        }
    }

    /// Forget everything: the window moved to another place.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flip_opens_then_closes_and_a_clear_forgets() {
        let v = ViewState::default();
        assert!(!v.is_open("menu"));
        assert!(v.flip("menu"));
        assert!(v.clone().is_open("menu"), "a clone shares the state");
        assert!(!v.flip("menu"));
        v.set("cap", Some("40".into()));
        assert_eq!(v.get("cap").as_deref(), Some("40"));
        v.clear();
        assert_eq!(v.get("cap"), None);
    }
}
