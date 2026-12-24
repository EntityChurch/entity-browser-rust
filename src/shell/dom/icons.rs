//! i18n-ignore-file — SVG drawing markup only; no text a person reads.
//! **Icons, as inline SVG** — never a font glyph and never emoji (`B-131`).
//!
//! entity-apps learned the first half on a phone: *"Inline SVG, never a font
//! glyph… U+23FB ⏻ is missing from common Android fonts"* (`sdk/vm/vm-sdk.js`).
//! Emoji are the same problem one step further: their look is the platform's,
//! so a folder is a yellow cartoon on one machine and a grey box on another.
//!
//! Every icon is a 24-unit stroke drawing in `currentColor`, so it takes the
//! colour the surrounding CSS gives it (`.fm-icon[data-kind]` in `dom/style.rs`)
//! and follows the theme. The markup is a fixed string from this file — nothing
//! a person or a peer wrote is ever interpolated into it.

use crate::shell::dom::util;
use crate::base::file_types::Group;
use web_sys::Element;

const PAGE: &str = r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>"#;

fn body(group: Group) -> String {
    match group {
        Group::Folder => {
            r#"<path class="fill" d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#.into()
        }
        Group::Picture => {
            r#"<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="M21 16l-5-5L5 20"/>"#.into()
        }
        Group::Document => format!(r#"{PAGE}<path d="M9 13h6M9 17h6"/>"#),
        Group::Text => format!(r#"{PAGE}<path d="M9 12h6M9 15h6M9 18h3"/>"#),
        Group::Pdf => format!(r#"{PAGE}<path d="M8 13h8M8 17h5"/>"#),
        Group::Spreadsheet => format!(r#"{PAGE}<path d="M8 12h8v6H8zM12 12v6M8 15h8"/>"#),
        Group::Presentation => r#"<rect x="3" y="4" width="18" height="12" rx="1"/><path d="M12 16v4M8 20h8"/>"#.into(),
        Group::Sound => {
            r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#.into()
        }
        Group::Video => r#"<rect x="2" y="6" width="14" height="12" rx="2"/><path d="M16 10l6-3v10l-6-3z"/>"#.into(),
        Group::Archive => {
            r#"<rect x="3" y="4" width="18" height="4" rx="1"/><path d="M5 8v11a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8M10 12h4"/>"#.into()
        }
        Group::Code => format!(r#"{PAGE}<path d="M10 12l-2 2 2 2M14 12l2 2-2 2"/>"#),
        Group::Other => PAGE.into(),
    }
}

fn kind_attr(group: Group) -> &'static str {
    match group {
        Group::Folder => "folder",
        Group::Picture => "picture",
        Group::Document | Group::Text | Group::Pdf => "document",
        Group::Spreadsheet => "spreadsheet",
        Group::Presentation => "presentation",
        Group::Sound => "sound",
        Group::Video => "video",
        Group::Archive => "archive",
        Group::Code => "code",
        Group::Other => "other",
    }
}

/// A file or folder icon, decorative (`aria-hidden`): the row's name and its
/// *Kind* column carry the meaning for anyone who cannot see it.
pub fn file_icon(group: Group) -> Element {
    let span = util::create_element_with_class("span", "fm-icon");
    span.set_attribute("data-kind", kind_attr(group)).ok();
    span.set_attribute("aria-hidden", "true").ok();
    span.set_inner_html(&svg(&body(group)));
    span
}

/// A toolbar glyph.
#[derive(Debug, Clone, Copy)]
pub enum Tool {
    Up,
    NewFolder,
    Search,
    /// The command palette's button: a prompt and a line.
    Commands,
}

pub fn tool_icon(tool: Tool) -> Element {
    let d = match tool {
        Tool::Up => r#"<path d="M12 19V5M5 12l7-7 7 7"/>"#,
        Tool::NewFolder => {
            r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10v6M9 13h6"/>"#
        }
        Tool::Search => r#"<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>"#,
        Tool::Commands => r#"<path d="M5 7l5 5-5 5M12 18h7"/>"#,
    };
    let span = util::create_element_with_class("span", "fm-tool-icon");
    span.set_attribute("aria-hidden", "true").ok();
    span.set_inner_html(&svg(d));
    span
}

fn svg(inner: &str) -> String {
    format!(
        r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" focusable="false">{inner}</svg>"#
    )
}
