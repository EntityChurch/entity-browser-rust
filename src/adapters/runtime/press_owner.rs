//! **Which window pressed** — so an attempt's outcome shows in the window it
//! was pressed in, not in every window of that type (`B-262`, 12-03).
//!
//! The attempt slots are one per app, and the press that starts one happens in
//! the DOM, while the attempt itself starts later in the app, with no window id
//! on the action. So the press **claims** ([`PressOwner::claim`]) and the
//! attempt **takes** the claim when it starts ([`PressOwner::start`]). An attempt
//! nobody claimed — a Shell verb, a pairing — is unowned and shows everywhere,
//! which is what every attempt did before.
//!
//! A window id is a plain `u64` here: this part sits below the shell.

use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct PressOwner {
    /// `(claimed by a press, not yet taken; the attempt's owner)`.
    inner: Arc<Mutex<(Option<u64>, Option<u64>)>>,
}

impl PressOwner {
    /// The window `wid` was pressed; the next attempt to start is its.
    pub fn claim(&self, wid: u64) {
        if let Ok(mut g) = self.inner.lock() {
            g.0 = Some(wid);
        }
    }

    /// An attempt starts: it belongs to the window that claimed it, or to
    /// nobody.
    pub fn start(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.1 = g.0.take();
        }
    }

    /// An attempt changed without starting (a refusal before it began, a
    /// result): a pending claim still lands, or the owner stays.
    pub fn touch(&self) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(p) = g.0.take() {
                g.1 = Some(p);
            }
        }
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            *g = (None, None);
        }
    }

    /// Does the window `wid` show this attempt? The one that pressed it does,
    /// and every window does when nobody did.
    pub fn shown_in(&self, wid: u64) -> bool {
        self.inner.lock().map(|g| g.1.is_none_or(|o| o == wid)).unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_that_pressed_shows_it_and_an_unclaimed_attempt_shows_everywhere() {
        let o = PressOwner::default();
        assert!(o.shown_in(1) && o.shown_in(2), "nothing pressed yet");
        o.claim(1);
        o.start();
        assert!(o.shown_in(1));
        assert!(!o.shown_in(2), "another window of the same type must not show window 1's press");
        // A result keeps the owner.
        o.touch();
        assert!(o.shown_in(1) && !o.shown_in(2));
        // The next attempt nobody claimed is everybody's again.
        o.start();
        assert!(o.shown_in(1) && o.shown_in(2));
        // A refusal before any start still lands on the window that pressed.
        o.claim(2);
        o.touch();
        assert!(o.shown_in(2) && !o.shown_in(1));
        o.clear();
        assert!(o.shown_in(1) && o.shown_in(2));
    }
}
