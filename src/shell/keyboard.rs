//! **The keyboard** — what is bound, in ONE table that the listener matches
//! against and the Keybinds window lists (`AP77`: the panel cannot drift from
//! what a key does, because both read [`GLOBAL`]).
//!
//! A first slice, on the operator's scope (12-03): *"review the key bindings,
//! get the panel, and then maybe do one binding for menu / new app … and maybe
//! another one that flips through your windows. We don't need to do the whole
//! thing."* Three bindings then, four since the palette (12-17 (l)), all on **Alt**:
//!
//! - **Alt+A** — open Apps with the cursor in its search (`Action::OpenWindow`).
//! - **Alt+]** / **Alt+[** — the next / previous window, in the taskbar's order
//!   (`Action::StepWindow`).
//! - **Alt+K** — the command palette, a search over every command (12-17 (l), toolset model §4b). The
//!   renderer opens it itself; no frame in between.
//!
//! ⛔ **Why Alt, and why these keys.** The browser keeps Ctrl+W/T/N/Tab, F5 and
//! F11, and no page can take them; Alt+←/→ are Back and Forward; on Linux
//! Firefox an Alt+letter opens a menu only for the menu bar's letters (F E V S B
//! T H), which A is not. Matched on **`code`, the physical key**, never `key`:
//! on a Mac Option+A arrives as `key == "å"`.
//!
//! ⛔ **A binding never steals a character you are typing.** On a Mac, Option+key
//! TYPES (`å`, `‘`), so in a text field the press is left to the field; outside
//! one it is ours. Everywhere else Alt+key types nothing, so it is ours even in
//! a field — which is what lets Alt+] work straight after Alt+A has put you in
//! the Apps search.
//!
//! ⚠ **Focus inside a running app's frame never reaches us.** The frame is
//! another document; its key events do not bubble into ours, and entity-apps'
//! embedding contract forwards none (`EMBEDDING.md`, read 12-03). The panel
//! says so rather than pretending otherwise.
//!
//! [`FIELDS`] is the other half of the panel — the keys particular fields
//! already handle. Those listeners live beside their fields, so the table
//! cannot be what they match against; instead a test holds it to the source in
//! both directions (every row's keys are in its file, and every file with a key
//! listener has a row).
//!
//! Pure and native: the DOM half is `crate::shell::dom` (the listener in
//! `DomRenderer::try_new`, the window in `dom/keybinds.rs`).

use crate::shell::windowing::window::WindowId;

/// What a binding does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// The command palette (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §4b).
    OpenPalette,
    OpenApps,
    NextWindow,
    PreviousWindow,
}

/// One app-wide binding: Alt + the key at `code`.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    pub command: Command,
    /// `KeyboardEvent.code` — the physical key.
    pub code: &'static str,
    /// What the key cap says on a US layout, for the panel.
    pub cap: &'static str,
    /// The i18n key of what it does.
    pub what: &'static str,
}

/// ⭐ **Every app-wide binding.** The listener matches against this and the
/// panel lists it; add a row and both have it.
pub const GLOBAL: &[Binding] = &[
    Binding { command: Command::OpenPalette, code: "KeyK", cap: "K", what: "keyboard.command_palette" },
    Binding { command: Command::OpenApps, code: "KeyA", cap: "A", what: "keyboard.open_apps" },
    Binding { command: Command::NextWindow, code: "BracketRight", cap: "]", what: "keyboard.next_window" },
    Binding { command: Command::PreviousWindow, code: "BracketLeft", cap: "[", what: "keyboard.previous_window" },
];

/// One key press, as much of it as the decision reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct Press<'a> {
    pub code: &'a str,
    pub key: &'a str,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
    /// Focus is in something a person types into (input, textarea, editable).
    pub in_text_field: bool,
    /// The platform's Option key types characters (macOS, iOS).
    pub option_types: bool,
}

/// Which binding, if any, this press is.
pub fn command_for(p: &Press<'_>) -> Option<Command> {
    if !p.alt || p.ctrl || p.meta || p.shift {
        return None;
    }
    let b = GLOBAL.iter().find(|b| b.code == p.code)?;
    // Option+key on a Mac typed a character into the field; leave it there.
    let typed = p.key.chars().count() == 1 && !p.key.eq_ignore_ascii_case(b.cap);
    if p.in_text_field && p.option_types && typed {
        return None;
    }
    Some(b.command)
}

/// The chord as the panel shows it: `Alt+A`, or `⌥A` where Alt is Option.
pub fn chord(b: &Binding, mac: bool) -> String {
    if mac {
        format!("⌥{}", b.cap) // i18n-ignore — a key chord, not prose
    } else {
        format!("Alt+{}", b.cap) // i18n-ignore — a key chord, not prose
    }
}

/// The window after (or before) `current` in `order`, wrapping. With no
/// current window — nothing focused, or one that is not in `order` — forward
/// starts at the first and backward at the last. `None` only when `order` is
/// empty.
pub fn step(order: &[WindowId], current: Option<WindowId>, forward: bool) -> Option<WindowId> {
    let n = order.len();
    if n == 0 {
        return None;
    }
    let i = match current.and_then(|c| order.iter().position(|&w| w == c)) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    };
    Some(order[i])
}

/// A key a particular field already handles — listed in the panel, matched by
/// the field's own listener.
#[derive(Debug, Clone, Copy)]
pub struct FieldBinding {
    /// i18n key of where it works (usually the window's name).
    pub place: &'static str,
    /// The keys as the panel shows them.
    pub keys: &'static str,
    /// i18n key of what they do.
    pub what: &'static str,
    /// The file whose listener handles them, from the crate root.
    #[cfg_attr(not(test), allow(dead_code))] // read by the drift test only
    pub source: &'static str,
    /// The `KeyboardEvent.key` values that listener matches — held to the
    /// source by `field_rows_match_their_listeners`.
    #[cfg_attr(not(test), allow(dead_code))] // read by the drift test only
    pub literals: &'static [&'static str],
}

/// The keys individual fields handle today (inventoried 12-03 (e) from
/// `grep -rn '"keydown"' src`).
pub const FIELDS: &[FieldBinding] = &[
    FieldBinding { place: "palette.title", keys: "↑ ↓ · Enter · Esc", what: "keyboard.field.palette", source: "src/shell/dom/command_palette.rs", literals: &["ArrowUp", "ArrowDown", "Enter", "Escape"] }, // i18n-ignore — key names
    FieldBinding { place: "window.shell", keys: "Enter", what: "keyboard.field.run", source: "src/shell/dom/shell.rs", literals: &["Enter"] }, // i18n-ignore — key names
    FieldBinding { place: "window.shell", keys: "↑ ↓", what: "keyboard.field.history", source: "src/shell/dom/shell.rs", literals: &["ArrowUp", "ArrowDown"] }, // i18n-ignore — key names
    FieldBinding { place: "window.shell", keys: "Tab", what: "keyboard.field.complete", source: "src/shell/dom/shell.rs", literals: &["Tab"] }, // i18n-ignore — key names
    FieldBinding { place: "window.shell", keys: "Ctrl+L", what: "keyboard.field.clear", source: "src/shell/dom/shell.rs", literals: &["l", "L"] }, // i18n-ignore — key names
    FieldBinding { place: "window.chat", keys: "Enter", what: "keyboard.field.send", source: "src/shell/dom/chat.rs", literals: &["Enter"] }, // i18n-ignore — key names
    FieldBinding { place: "window.user_guide", keys: "Enter", what: "keyboard.field.guide_search", source: "src/shell/dom/guide.rs", literals: &["Enter"] }, // i18n-ignore — key names
    FieldBinding { place: "window.chain_trace", keys: "Enter", what: "keyboard.field.trace", source: "src/shell/dom/chain_trace.rs", literals: &["Enter"] }, // i18n-ignore — key names
    FieldBinding { place: "window.files", keys: "Enter · Esc", what: "keyboard.field.form", source: "src/shell/dom/files.rs", literals: &["Enter", "Escape"] }, // i18n-ignore — key names
    FieldBinding { place: "window.peer_connections", keys: "Enter · Esc", what: "keyboard.field.form", source: "src/shell/dom/peer_connections.rs", literals: &["Enter", "Escape"] }, // i18n-ignore — key names
    FieldBinding { place: "window.system_overview", keys: "Enter · Space", what: "keyboard.field.pick_peer", source: "src/shell/dom/system_overview.rs", literals: &["Enter", " "] }, // i18n-ignore — key names
    FieldBinding { place: "window.site_browser", keys: "Esc", what: "keyboard.field.close_image", source: "src/shell/dom/content_site.rs", literals: &["Escape"] }, // i18n-ignore — key names
    FieldBinding { place: "window.apps", keys: "Enter · Esc", what: "keyboard.field.file_picker", source: "src/shell/dom/app_fs.rs", literals: &["Escape", "Enter"] }, // i18n-ignore — key names
    FieldBinding { place: "window.apps", keys: "Esc", what: "keyboard.field.hand_chooser", source: "src/shell/dom/app_hand.rs", literals: &["Escape"] }, // i18n-ignore — key names
    // The Terminal's screen takes every key for the shell (xterm.js encodes them, `shell::dom::xterm`);
    // the page keeps ⌘ and Ctrl+Shift+C / V.
    FieldBinding { place: "window.terminal", keys: "Ctrl+Shift+V", what: "keyboard.field.terminal", source: "src/shell/dom/terminal.rs", literals: &[] }, // i18n-ignore — key names
];

#[cfg(test)]
mod tests {
    use super::*;

    fn press<'a>(code: &'a str, key: &'a str) -> Press<'a> {
        Press { code, key, alt: true, ..Default::default() }
    }

    #[test]
    fn alt_and_the_physical_key_is_the_binding() {
        assert_eq!(command_for(&press("KeyA", "a")), Some(Command::OpenApps));
        assert_eq!(command_for(&press("BracketRight", "]")), Some(Command::NextWindow));
        assert_eq!(command_for(&press("BracketLeft", "[")), Some(Command::PreviousWindow));
        // Not without Alt, and not with any other modifier on top.
        assert_eq!(command_for(&Press { alt: false, ..press("KeyA", "a") }), None);
        for p in [
            Press { ctrl: true, ..press("KeyA", "a") },
            Press { meta: true, ..press("KeyA", "a") },
            Press { shift: true, ..press("KeyA", "A") },
        ] {
            assert_eq!(command_for(&p), None, "{p:?}");
        }
        assert_eq!(command_for(&press("KeyB", "b")), None);
    }

    #[test]
    fn a_binding_never_steals_a_character_being_typed() {
        // A Mac types å for Option+A: in a field that is the person's letter…
        let mac_field = Press { in_text_field: true, option_types: true, ..press("KeyA", "å") };
        assert_eq!(command_for(&mac_field), None);
        // …outside one, it is ours.
        assert_eq!(command_for(&Press { in_text_field: false, ..mac_field }), Some(Command::OpenApps));
        // Elsewhere Alt+A types nothing, so it is ours in a field too — which
        // is what lets Alt+] work right after Alt+A lands in the Apps search.
        let linux_field = Press { in_text_field: true, ..press("BracketRight", "]") };
        assert_eq!(command_for(&linux_field), Some(Command::NextWindow));
        // A Mac whose Option did NOT type (key is the cap itself) is ours.
        let mac_plain = Press { in_text_field: true, option_types: true, ..press("KeyA", "a") };
        assert_eq!(command_for(&mac_plain), Some(Command::OpenApps));
    }

    #[test]
    fn step_wraps_and_starts_at_an_end_with_no_current_window() {
        let order = [4u64, 9, 2];
        assert_eq!(step(&order, Some(4), true), Some(9));
        assert_eq!(step(&order, Some(2), true), Some(4));
        assert_eq!(step(&order, Some(4), false), Some(2));
        assert_eq!(step(&order, None, true), Some(4));
        assert_eq!(step(&order, None, false), Some(2));
        // A current window not in the order (parked, or closed) is "none".
        assert_eq!(step(&order, Some(7), true), Some(4));
        assert_eq!(step(&[5], Some(5), true), Some(5));
        assert_eq!(step(&[], Some(5), true), None);
    }

    #[test]
    fn every_binding_has_a_distinct_key_and_a_message() {
        for (i, a) in GLOBAL.iter().enumerate() {
            assert!(GLOBAL[i + 1..].iter().all(|b| b.code != a.code), "{} bound twice", a.code);
            assert!(crate::i18n::catalog_has("en", a.what), "{} has no message", a.what);
        }
        for f in FIELDS {
            assert!(crate::i18n::catalog_has("en", f.place), "{} has no message", f.place);
            assert!(crate::i18n::catalog_has("en", f.what), "{} has no message", f.what);
        }
    }

    /// ⭐ **The panel's field rows cannot drift from the listeners**, in both
    /// directions: every key a row names is matched in its file, and every file
    /// that listens for a key has a row. The second is the one that catches a
    /// new binding nobody listed.
    #[test]
    fn field_rows_match_their_listeners() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for f in FIELDS {
            let src = std::fs::read_to_string(root.join(f.source)).unwrap();
            for lit in f.literals {
                assert!(src.contains(&format!("\"{lit}\"")), "{} does not match \"{lit}\"", f.source);
            }
        }
        // `app_host/input.rs` is the running app's own keys, on the app's
        // window — the panel's note, not a row.
        // `dom/mod.rs` is the document listener that matches GLOBAL, and the
        // arrow keys on a resize grip or a desk divider once Tab has reached
        // it — keyboard access to a drag handle, not a shortcut anyone looks
        // up, so the window does not list it (the operator, 12-03 (f)).
        // `dom/components.rs` is the same: the arrow keys on a panel bar (`side_split`, 12-21 (o)).
        const NOT_A_ROW: &[&str] = &["src/shell/dom/mod.rs", "src/shell/dom/components.rs"];
        let mut listening = Vec::new();
        for dir in ["src/shell/dom"] {
            for e in std::fs::read_dir(root.join(dir)).unwrap() {
                let p = e.unwrap().path();
                let src = std::fs::read_to_string(&p).unwrap();
                if src.contains("\"keydown\"") || src.contains("\"keyup\"") || src.contains("\"keypress\"") {
                    listening.push(format!("{dir}/{}", p.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        for file in listening.iter().filter(|f| !NOT_A_ROW.contains(&f.as_str())) {
            assert!(
                FIELDS.iter().any(|f| f.source == file),
                "{file} listens for keys and the Keyboard panel does not list them (add a FIELDS row)"
            );
        }
    }
}
