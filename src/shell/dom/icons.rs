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
    /// The notification centre's button: a bell.
    Bell,
    /// The User Guide's button: an open book.
    Guide,
}

pub fn tool_icon(tool: Tool) -> Element {
    let d = match tool {
        Tool::Up => r#"<path d="M12 19V5M5 12l7-7 7 7"/>"#,
        Tool::NewFolder => {
            r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10v6M9 13h6"/>"#
        }
        Tool::Search => r#"<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>"#,
        Tool::Commands => r#"<path d="M5 7l5 5-5 5M12 18h7"/>"#,
        Tool::Bell => r#"<path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 20a2 2 0 0 0 4 0"/>"#,
        Tool::Guide => r#"<path d="M3 5h6a3 3 0 0 1 3 3v12a2 2 0 0 0-2-2H3zM21 5h-6a3 3 0 0 0-3 3v12a2 2 0 0 1 2-2h7z"/>"#,
    };
    let span = util::create_element_with_class("span", "fm-tool-icon");
    span.set_attribute("aria-hidden", "true").ok();
    span.set_inner_html(&svg(d));
    span
}

/// The User Guide's big icons (`crate::shell::guide::Icon`): a topic, or the glossary. Sized by `.guide-icon` in
/// `dom/style.rs`, in the accent colour.
pub fn guide_icon(icon: crate::shell::guide::Icon) -> Element {
    use crate::shell::guide::Icon;
    let d = match icon {
        Icon::Glossary => r#"<path d="M3 19l4-13 4 13M4.4 15h5.2M14 9h7M14 13h7M14 17h5"/>"#,
        Icon::Start => r#"<circle cx="12" cy="12" r="9"/><path d="M15.5 8.5l-2 5-5 2 2-5z"/>"#,
        Icon::Apps => {
            r#"<rect x="4" y="4" width="6" height="6" rx="1.5"/><rect x="14" y="4" width="6" height="6" rx="1.5"/><rect x="4" y="14" width="6" height="6" rx="1.5"/><rect x="14" y="14" width="6" height="6" rx="1.5"/>"#
        }
        Icon::Themes => {
            r#"<path d="M12 3a9 9 0 1 0 0 18 2 2 0 0 0 1.5-3.3 2 2 0 0 1 1.5-3.3h2.2A4.8 4.8 0 0 0 21 9.6C21 5.9 17 3 12 3z"/><circle cx="7.5" cy="11" r="1"/><circle cx="10" cy="7" r="1"/><circle cx="15" cy="7.5" r="1"/>"#
        }
        Icon::Peers => {
            r#"<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="12" cy="18" r="2.5"/><path d="M8.5 6h7M7.3 8.2l3.5 7.6M16.7 8.2l-3.5 7.6"/>"#
        }
        Icon::Sharing => {
            r#"<circle cx="18" cy="5" r="2.5"/><circle cx="6" cy="12" r="2.5"/><circle cx="18" cy="19" r="2.5"/><path d="M8.2 10.8l7.6-4.6M8.2 13.2l7.6 4.6"/>"#
        }
        Icon::Making => r#"<path d="M8 7l-5 5 5 5M16 7l5 5-5 5M14 4l-4 16"/>"#,
        Icon::Hosting => {
            r#"<rect x="4" y="4" width="16" height="7" rx="1.5"/><rect x="4" y="13" width="16" height="7" rx="1.5"/><path d="M8 7.5h.01M8 16.5h.01"/>"#
        }
        // A tree: a root and three branches, each ending at an entity.
        Icon::Tree => r#"<circle cx="6" cy="5" r="2"/><circle cx="18" cy="12" r="2"/><circle cx="18" cy="19" r="2"/><circle cx="18" cy="5" r="2"/><path d="M6 7v12h10M6 12h10M8 5h8"/>"#,
        Icon::System => {
            r#"<path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>"#
        }
    };
    let span = util::create_element_with_class("span", "guide-icon");
    span.set_attribute("aria-hidden", "true").ok();
    span.set_inner_html(&svg(d));
    span
}

fn svg(inner: &str) -> String {
    format!(
        r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" focusable="false">{inner}</svg>"#
    )
}
