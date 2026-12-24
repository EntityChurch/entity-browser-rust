//! ⭐ **How long a keystroke takes to come back, on THIS link** (`B-426`; operator 12-21 (f): *"every other
//! experience I've had using one is pretty quick … maybe there's something I'm missing"*).
//!
//! `backend/tests/terminal_echo_latency.rs` measures the echo over loopback (≈ 16 ms, the page carried in
//! the doorbell's notification, no read). What a phone over WebRTC pays is that plus the link, and only the
//! person's own screen can measure it: so the pane times each keystroke to the first output after it,
//! and says which road brought it — **pushed** (the doorbell carried it: one round trip, as SSH) or **read
//! back** (the doorbell was silent and the page asked: two or more). Pure: the caller passes the clock.

use std::collections::VecDeque;

/// How many keystrokes the figure is the median of.
const KEPT: usize = 20;
/// Fewer than this and there is nothing to say yet.
const SHOWN_FROM: usize = 3;

/// The echo as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Echo {
    /// The median, in ms, rounded to 10.
    pub ms: u32,
    /// Most echoes came back inside the doorbell's notification.
    pub pushed: bool,
}

#[derive(Debug, Default)]
pub struct EchoClock {
    /// When the first keystroke not yet echoed was typed.
    waiting: Option<f64>,
    /// `(ms, pushed)` per echo, newest last.
    samples: VecDeque<(f64, bool)>,
}

impl EchoClock {
    /// A key was typed at `now`; the clock runs from the first one not yet echoed.
    pub fn typed(&mut self, now: f64) {
        self.waiting.get_or_insert(now);
    }

    /// Output reached the screen at `now`. The first after a keystroke is its echo. Returns whether what
    /// the window shows changed.
    pub fn shown(&mut self, now: f64, pushed: bool) -> bool {
        let Some(at) = self.waiting.take() else { return false };
        let before = self.echo();
        self.samples.push_back(((now - at).max(0.0), pushed));
        if self.samples.len() > KEPT {
            self.samples.pop_front();
        }
        self.echo() != before
    }

    /// The median echo and its usual road, once there are enough keystrokes to say.
    pub fn echo(&self) -> Option<Echo> {
        if self.samples.len() < SHOWN_FROM {
            return None;
        }
        let mut ms: Vec<f64> = self.samples.iter().map(|(ms, _)| *ms).collect();
        ms.sort_by(f64::total_cmp);
        let median = ms[ms.len() / 2];
        let pushed = self.samples.iter().filter(|(_, p)| *p).count() * 2 >= self.samples.len();
        Some(Echo { ms: ((median / 10.0).round() * 10.0) as u32, pushed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐ The echo is from the FIRST key not yet echoed to the first output after it; keys typed while
    /// waiting do not restart it, and output with nothing typed is not an echo.
    #[test]
    fn the_echo_runs_from_the_first_key_waiting_to_the_first_output() {
        let mut c = EchoClock::default();
        assert!(!c.shown(5.0, true), "output with nothing typed is not an echo");
        for (typed, more, shown) in [(0.0, 40.0, 120.0), (200.0, 230.0, 330.0), (400.0, 401.0, 541.0)] {
            c.typed(typed);
            c.typed(more);
            c.shown(shown, true);
        }
        assert_eq!(c.echo(), Some(Echo { ms: 130, pushed: true }), "median of 120, 130, 141");
    }

    /// Nothing is said before three keystrokes; the road is the usual one, and the figure moves only
    /// when the median or the road does.
    #[test]
    fn it_says_nothing_until_three_and_names_the_usual_road() {
        let mut c = EchoClock::default();
        let mut t = 0.0;
        let mut key = |c: &mut EchoClock, ms: f64, pushed: bool| {
            c.typed(t);
            let changed = c.shown(t + ms, pushed);
            t += 1000.0;
            changed
        };
        assert!(!key(&mut c, 300.0, false));
        assert!(!key(&mut c, 300.0, false));
        assert_eq!(c.echo(), None);
        assert!(key(&mut c, 300.0, true), "the third says something");
        assert_eq!(c.echo(), Some(Echo { ms: 300, pushed: false }), "two of three were read back");
        assert!(!key(&mut c, 302.0, false), "the same figure: no redraw");
        for _ in 0..KEPT {
            key(&mut c, 80.0, true);
        }
        assert_eq!(c.echo(), Some(Echo { ms: 80, pushed: true }), "only the last {KEPT} count");
    }
}
