//! ⭐ **Predictive local echo** (`B-426`; ruled by the operator 12-21 (k): *build it as mosh does*).
//!
//! A key travels to B and its echo travels back before anything is drawn, so on a slow link every
//! character costs a round trip. SSH feels the same; what hides it is **mosh's prediction**: draw a
//! printable key at the cursor AT ONCE, underlined, and replace it with the real output when that
//! arrives. VS Code's terminal *local echo* is the same idea.
//!
//! The rules, each one mosh's:
//! - **Only a printable key** (one ASCII character, `0x20..=0x7e`). A paste, a control key, an arrow,
//!   Backspace: never predicted.
//! - **Never in a full-screen program** (the alternate screen), and never where the insert would push
//!   the line off its right edge — the caller says ([`Screen`]).
//! - **Only once the shell is known to echo.** After Enter or any control key the shell may be asking
//!   for a password, so the next key is NOT drawn; it is a *probe*, and only when its echo comes back
//!   are later keys drawn again. A password prompt never echoes, so nothing typed into it is shown.
//! - **Withdrawn if unconfirmed** ([`Predictor::expire`]): no output within [`EXPIRE_MS`] ⇒ the guesses
//!   come off and prediction waits for a probe again.
//! - **Only on a slow link** (`show`): at loopback speed the real echo is there first.
//!
//! How it draws, so the real output lands exactly where it would have: a guess is INSERTED (IRM,
//! `CSI 4 h`) and underlined; to take guesses back the cursor steps left over them and deletes them
//! (`CSI n D`, `CSI n P`), which shifts the rest of the line back as it was. Pure: bytes in, bytes out.

use std::collections::VecDeque;

/// Unconfirmed guesses are withdrawn after this long with no output.
pub const EXPIRE_MS: f64 = 1_000.0;
/// Predict only when this link's echo is at least this slow.
pub const SLOW_ECHO_MS: u32 = 40;

/// What the screen allows, read by the caller at the moment a key is typed.
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    /// A full-screen program has the alternate screen: never predict there.
    pub alternate: bool,
    /// The line has room for one more character without pushing anything off its right edge.
    pub room: bool,
}

#[derive(Debug, Default)]
pub struct Predictor {
    /// The guesses on screen now, oldest first.
    pending: VecDeque<u8>,
    /// When the oldest guess was drawn.
    since: Option<f64>,
    /// The shell is known to echo: the last probe came back.
    confirmed: bool,
    /// A key typed while not confirmed, waiting to be seen in the output.
    probe: Option<u8>,
}

fn undo(n: usize) -> Vec<u8> {
    if n == 0 {
        return Vec::new();
    }
    format!("\x1b[{n}D\x1b[{n}P").into_bytes()
}

fn draw(chars: impl IntoIterator<Item = u8>) -> Vec<u8> {
    let mut out = b"\x1b[4h\x1b[4m".to_vec();
    out.extend(chars);
    out.extend_from_slice(b"\x1b[24m\x1b[4l");
    out
}

impl Predictor {
    /// A person typed `bytes` at `now`. Returns what to draw on the screen at once (often nothing).
    pub fn typed(&mut self, bytes: &[u8], screen: Screen, show: bool, now: f64) -> Vec<u8> {
        let printable = bytes.len() == 1 && (0x20..=0x7e).contains(&bytes[0]);
        if !printable {
            // Enter, a control key, an escape sequence: what comes next may not echo (a password).
            // Backspace is the one key that leaves the shell echoing.
            if bytes != [0x7f] {
                self.confirmed = false;
                self.probe = None;
            }
            return Vec::new();
        }
        let ch = bytes[0];
        if !self.confirmed {
            self.probe.get_or_insert(ch);
            return Vec::new();
        }
        if !show || screen.alternate || !screen.room {
            return Vec::new();
        }
        self.pending.push_back(ch);
        self.since.get_or_insert(now);
        draw([ch])
    }

    /// The program printed `bytes`. Returns what to write instead: the guesses taken back, the real output,
    /// and the guesses it has not confirmed yet drawn again after it.
    pub fn output(&mut self, bytes: &[u8]) -> Vec<u8> {
        if let Some(p) = self.probe {
            if bytes.contains(&p) {
                self.confirmed = true;
                self.probe = None;
            }
        }
        if self.pending.is_empty() {
            return bytes.to_vec();
        }
        let mut out = undo(self.pending.len());
        out.extend_from_slice(bytes);
        // Each byte that is the oldest guess confirms it; anything else means the shell did something we did
        // not predict, and every guess goes.
        for &b in bytes {
            if self.pending.front() == Some(&b) {
                self.pending.pop_front();
            } else {
                self.pending.clear();
                break;
            }
        }
        if self.pending.is_empty() {
            self.since = None;
        } else {
            out.extend(draw(self.pending.iter().copied()));
        }
        out
    }

    /// Called at `now` (a timer after each guess): guesses older than [`EXPIRE_MS`] with no output come off.
    pub fn expire(&mut self, now: f64) -> Vec<u8> {
        match self.since {
            Some(at) if now - at >= EXPIRE_MS => {
                let out = undo(self.pending.len());
                self.pending.clear();
                self.since = None;
                self.confirmed = false;
                out
            }
            _ => Vec::new(),
        }
    }

    /// How many guesses are on screen.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: Screen = Screen { alternate: false, room: true };

    /// Get the shell confirmed: a probe key and its echo.
    fn confirmed() -> Predictor {
        let mut p = Predictor::default();
        assert!(p.typed(b"l", OK, true, 0.0).is_empty(), "the first key is a probe, not drawn");
        assert_eq!(p.output(b"l"), b"l");
        p
    }

    /// ⭐ A confirmed shell: a key is drawn at once, and its echo takes the guess back and writes the real byte.
    #[test]
    fn a_key_is_drawn_at_once_and_its_echo_replaces_it() {
        let mut p = confirmed();
        assert_eq!(p.typed(b"s", OK, true, 10.0), b"\x1b[4h\x1b[4ms\x1b[24m\x1b[4l");
        assert_eq!(p.pending(), 1);
        assert_eq!(p.output(b"s"), b"\x1b[1D\x1b[1Ps");
        assert_eq!(p.pending(), 0);
    }

    /// Three keys ahead, one echo back: the two unconfirmed guesses are drawn again after it.
    #[test]
    fn an_echo_confirms_the_oldest_and_the_rest_stay_drawn() {
        let mut p = confirmed();
        for (i, k) in [b"a", b"b", b"c"].iter().enumerate() {
            p.typed(*k, OK, true, i as f64);
        }
        let out = p.output(b"a");
        assert_eq!(out, [b"\x1b[3D\x1b[3Pa".as_slice(), b"\x1b[4h\x1b[4mbc\x1b[24m\x1b[4l"].concat());
        assert_eq!(p.pending(), 2);
    }

    /// Output that is not the guess (the shell redrew the line, completion, an error) takes every guess back.
    #[test]
    fn output_that_is_not_the_guess_takes_every_guess_back() {
        let mut p = confirmed();
        p.typed(b"a", OK, true, 0.0);
        p.typed(b"b", OK, true, 0.0);
        assert_eq!(p.output(b"\x07"), b"\x1b[2D\x1b[2P\x07");
        assert_eq!(p.pending(), 0);
    }

    /// ⛔ **A password is never shown**: after Enter the shell is not known to echo, so the next key is a probe
    /// and is not drawn — and since a password prompt never echoes it, nothing after it is drawn either.
    #[test]
    fn after_enter_nothing_is_drawn_until_an_echo_comes_back() {
        let mut p = confirmed();
        assert!(p.typed(b"\r", OK, true, 0.0).is_empty());
        p.output(b"\r\nPassword: ");
        for k in [b"h", b"u", b"n", b"t"] {
            assert!(p.typed(k, OK, true, 1.0).is_empty(), "a key typed into a password prompt was drawn");
        }
        // The prompt does not echo; Enter again, and a shell that echoes is confirmed by the next probe.
        p.typed(b"\r", OK, true, 2.0);
        p.output(b"\r\n$ ");
        assert!(p.typed(b"x", OK, true, 3.0).is_empty());
        p.output(b"x");
        assert!(!p.typed(b"y", OK, true, 4.0).is_empty(), "an echoing shell was not predicted again");
    }

    /// Never in a full-screen program, never at the edge, never a paste or a control key, never on a fast link.
    #[test]
    fn what_is_never_predicted() {
        let mut p = confirmed();
        assert!(p.typed(b"a", Screen { alternate: true, room: true }, true, 0.0).is_empty(), "alternate screen");
        assert!(p.typed(b"a", Screen { alternate: false, room: false }, true, 0.0).is_empty(), "no room");
        assert!(p.typed(b"a", OK, false, 0.0).is_empty(), "a fast link");
        assert!(p.typed(b"paste", OK, true, 0.0).is_empty(), "a paste");
        assert!(p.typed(b"\x1b[A", OK, true, 0.0).is_empty(), "an arrow");
        assert!(p.typed(b"a", OK, true, 0.0).is_empty(), "after an escape sequence the next key is a probe");
        let mut p = confirmed();
        p.typed(&[0x7f], OK, true, 0.0);
        assert!(!p.typed(b"a", OK, true, 0.0).is_empty(), "Backspace left the shell unconfirmed");
    }

    /// No output within the limit: the guesses come off, and prediction waits for a probe again.
    #[test]
    fn unconfirmed_guesses_are_withdrawn() {
        let mut p = confirmed();
        p.typed(b"a", OK, true, 100.0);
        p.typed(b"b", OK, true, 200.0);
        assert!(p.expire(100.0 + EXPIRE_MS - 1.0).is_empty());
        assert_eq!(p.expire(100.0 + EXPIRE_MS), b"\x1b[2D\x1b[2P");
        assert_eq!(p.pending(), 0);
        assert!(p.typed(b"c", OK, true, 2000.0).is_empty(), "withdrawn, yet the next key was drawn");
        // Output after a withdrawal is written as it came.
        assert_eq!(p.output(b"ab"), b"ab");
    }
}
