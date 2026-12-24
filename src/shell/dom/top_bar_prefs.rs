//! **The top bar's two settings, on the page** (operator 12-18; `SettingsState::top_banners`,
//! `SettingsState::command_palette`). The app reads them once a second with the status bar's gauges
//! (`shell::app::status`) and mirrors each onto `<html>` as an attribute; `index.html`'s CSS does the hiding:
//!
//! - `data-top-bars="off"` hides every element tagged `data-top-bar` (the three bar creators:
//!   `adapters::desktop::top_banner`, the storage banner and the save banner). Each is still a standing entry in the
//!   notification centre while it holds (model §6), so off loses nothing.
//! - `data-command-palette="off"` hides `#palette-toggle`, and Alt+K reads [`palette_on`] and does nothing.
//!
//! Absent attributes mean ON, so the page before the first read behaves as the defaults say.

const BANNERS: &str = "data-top-bars"; // i18n-ignore — attribute name
const PALETTE: &str = "data-command-palette"; // i18n-ignore — attribute name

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

/// Is the command palette offered? `true` until the first read says otherwise.
pub fn palette_on() -> bool {
    root().and_then(|r| r.get_attribute(PALETTE)).as_deref() != Some("off")
}
