//! **The top bar's two settings, on the page** (operator 12-18; `SettingsState::top_banners`,
//! `SettingsState::command_palette`). The app reads them once a second with the status bar's gauges
//! (`shell::app::status`) and mirrors each onto `<html>` as an attribute; `index.html`'s CSS does the hiding:
//!
//! - `data-top-bars="off"` hides every element tagged `data-top-bar` (the three bar creators:
//!   `adapters::desktop::top_banner`, the storage banner and the save banner). Each is still a standing entry in the
//!   notification centre while it holds (model §6), so off loses nothing.
//! - `data-command-palette="off"` hides `#palette-toggle`, and Alt+K reads [`palette_on`] and does nothing.
//!
//! - `data-notice-bell="count|dot|mute"` — the bell's mode (`SettingsState::notice_bell`, toolset model §6b item 1):
//!   the bell's `data-count` drawn as a number, as a dot, or not at all; and the drop-down's switch shows which is on.
//!
//! - `data-notice-popups="on|off"` — pop-ups (`SettingsState::notice_popups`): read by [`popups_on`] when a
//!   notification arrives. **Absent means OFF** — the one attribute here whose default is off.
//!
//! Absent attributes (but that one) mean ON (and the bell counts), so the page before the first read behaves as the defaults say.

const BANNERS: &str = "data-top-bars"; // i18n-ignore — attribute name
const PALETTE: &str = "data-command-palette"; // i18n-ignore — attribute name
const BELL: &str = "data-notice-bell"; // i18n-ignore — attribute name
const POPUPS: &str = "data-notice-popups"; // i18n-ignore — attribute name

fn root() -> Option<web_sys::Element> {
    web_sys::window()?.document()?.document_element()
}

/// Mirror the two settings onto `<html>`; a write only when a value changed.
pub fn apply(top_banners: bool, command_palette: bool) {
    let Some(root) = root() else { return };
    for (name, on) in [(BANNERS, top_banners), (PALETTE, command_palette)] {
        let want = if on { "on" } else { "off" };
        if root.get_attribute(name).as_deref() != Some(want) {
            let _ = root.set_attribute(name, want);
        }
    }
}

/// Mirror the bell's mode onto `<html>` (and onto the drop-down's switch); a write only when it changed.
pub fn set_bell(mode: crate::base::notice_record::BellMode) {
    let Some(root) = root() else { return };
    if root.get_attribute(BELL).as_deref() != Some(mode.key()) {
        let _ = root.set_attribute(BELL, mode.key());
        crate::shell::dom::notice_bell::press(mode);
    }
}

/// Mirror *pop-ups* onto `<html>` (and onto the drop-down's switch); a write only when it changed.
pub fn set_popups(on: bool) {
    let Some(root) = root() else { return };
    let want = if on { "on" } else { "off" };
    if root.get_attribute(POPUPS).as_deref() != Some(want) {
        let _ = root.set_attribute(POPUPS, want);
        crate::shell::dom::notice_bell::press_popups(on);
    }
}

/// Does a counted notification show a pop-up? `false` until the first read says otherwise.
pub fn popups_on() -> bool {
    root().and_then(|r| r.get_attribute(POPUPS)).as_deref() == Some("on")
}

/// Is the command palette offered? `true` until the first read says otherwise.
pub fn palette_on() -> bool {
    root().and_then(|r| r.get_attribute(PALETTE)).as_deref() != Some("off")
}
