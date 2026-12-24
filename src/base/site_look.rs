//! **What this renderer brings to a themed site** (`APP-CONVENTION-THEME` DRAFT 1 §3.2, §4.1, §5.1)
//! — its own values beneath a theme's, its own page look where a theme applies no sheet, and the
//! frame's colours taken from a site's core values.
//!
//! The record, its forms and the page document are the convention's (`entity_sdk_site::{theme,
//! web}`); this file holds only our product choices. The colours are our default site palette
//! (`theme_tokens::SITE_TOKENS`' defaults), so a theme that sets nothing reads as an unthemed site.

use entity_sdk_site::theme::{css, ThemeValue, Values};

fn font(names: &[&str]) -> ThemeValue {
    ThemeValue::Font(names.iter().map(|s| s.to_string()).collect())
}

/// The renderer's own values (§3.2: *"the renderer's own value used in its place"*), beneath every
/// theme's.
pub fn renderer_values() -> Values {
    let c = |h: &str| ThemeValue::Color(h.to_string());
    let l = |v: &str| ThemeValue::Length(v.to_string());
    let sans = &["Segoe UI", "Roboto", "Helvetica Neue", "Arial", "sans-serif"];
    [
        ("background", c("#101018")),
        ("surface", c("#1b1b28")),
        ("text", c("#e2e2ea")),
        ("text_muted", c("#9aa3b2")),
        ("border", c("#2a2a3e")),
        ("accent", c("#9fd0ff")),
        ("on_accent", c("#101018")),
        ("link", c("#a6c0de")),
        ("font_body", font(sans)),
        ("font_heading", font(sans)),
        ("font_mono", font(&["SF Mono", "Menlo", "Consolas", "Liberation Mono", "monospace"])),
        ("type_scale", ThemeValue::Number(1.25)),
        ("line_height", ThemeValue::Number(1.6)),
        ("measure", l("46em")),
        ("radius", l("6px")),
        ("space", l("16px")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// The renderer's own page look, for a theme that ranks no sheet we apply (§4.1: the values alone).
/// It reads only the core names, so it shows what the values carry on their own.
pub const RENDERER_PAGE_CSS: &str = "\
body { margin: 0; background: var(--background); color: var(--text); font-family: var(--font-body); font-size: 16px; line-height: var(--line-height); }
main { width: min(var(--measure), 100% - 3rem); margin: 0 auto; padding: calc(var(--space) * 1.5) 0 calc(var(--space) * 5); }
h1, h2, h3 { color: var(--text); font-family: var(--font-heading); line-height: 1.25; }
h1 { font-size: calc(pow(var(--type-scale), 3) * 1em); }
h2 { font-size: calc(pow(var(--type-scale), 2) * 1em); }
h3 { font-size: calc(var(--type-scale) * 1em); }
a { color: var(--link, var(--accent)); }
code, pre { font-family: var(--font-mono); }
:not(pre) > code, pre { background: var(--surface); border-radius: var(--radius); }
:not(pre) > code { padding: 0.1em 0.3em; }
pre { padding: calc(var(--space) * 0.75); overflow-x: auto; }
blockquote { margin: 1.2em 0; padding-left: 1em; border-left: 3px solid var(--border); color: var(--text-muted); }
hr { border: 0; border-top: 1px solid var(--border); }
img { max-width: 100%; }
table { border-collapse: collapse; }
th, td { padding: 0.4em 0.7em; border-bottom: 1px solid var(--border); text-align: left; }
";

/// Which core value colours which of the frame's `--site-*` tokens (§5.1: a site's values MAY
/// colour the frame drawn around its pages). Core names only — a renderer knows no theme's own.
/// A token a theme leaves unset keeps the frame's default.
const FRAME: &[(&str, &[&str])] = &[
    ("--site-bg", &["background"]),
    ("--site-nav-bg", &["background"]),
    ("--site-sidebar-bg", &["background"]),
    ("--site-panel-bg", &["surface"]),
    ("--site-control-bg", &["surface"]),
    ("--site-toggle-bg", &["surface"]),
    ("--site-selected-bg", &["surface"]),
    ("--site-code-bg", &["surface"]),
    ("--site-text", &["text"]),
    ("--site-bc-current", &["text"]),
    ("--site-text-strong", &["text"]),
    ("--site-text-muted", &["text_muted"]),
    ("--site-text-muted-2", &["text_muted"]),
    ("--site-accent", &["accent"]),
    ("--site-control-text", &["accent"]),
    ("--site-link", &["link", "accent"]),
    ("--site-border", &["border"]),
    ("--site-border-2", &["border"]),
    ("--site-panel-border", &["border"]),
    ("--site-control-border", &["border"]),
];

/// Each frame `--site-*` token a site's values colour, with its value: what [`frame_tokens`] declares on the
/// live wrapper and the static export freezes into every rule of its frame, hover and open menu included (the
/// operator's 12-22 walk: those fell back to our default palette on a themed site).
pub fn frame_token_values(values: &Values) -> Vec<(&'static str, String)> {
    FRAME
        .iter()
        .filter_map(|(token, names)| {
            names.iter().find_map(|n| values.get(*n).filter(|v| v.as_color().is_some())).map(|v| (*token, css::value(v)))
        })
        .collect()
}

/// The frame's container-scoped `--site-*` declarations from a site's values in force, in the same
/// form as `theme_tokens::site_container_block` (bare `--site-x: v;` pairs for the wrapper's style).
/// Only colours reach it: a value's form is checked (`entity_sdk_site::theme::clean`) before it
/// gets here, so nothing a site wrote can close the declaration.
pub fn frame_tokens(values: &Values) -> String {
    let mut out = String::new();
    for (token, value) in frame_token_values(values) {
        out.push_str(&format!("{token}: {value};"));
    }
    if let Some(f) = values.get("font_body").filter(|v| matches!(v, ThemeValue::Font(_))) {
        // A declaration, not a `--site-*` token: the face is no palette's, so it has no
        // SITE_TOKENS default for a `var()` fallback to match (`theme_tokens`' invariant). Pushed
        // after the wrapper's own `font-family`, it wins on a themed site and is absent elsewhere.
        out.push_str(&format!("font-family: {};", css::value(f)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_renderer_values_are_every_core_name_in_its_form() {
        let v = renderer_values();
        for (name, form) in entity_sdk_site::theme::CORE {
            assert_eq!(v.get(*name).map(ThemeValue::form), Some(*form), "{name}");
        }
    }

    #[test]
    fn the_frame_takes_colours_only_and_falls_back_to_accent_for_links() {
        let mut v = Values::new();
        v.insert("background".into(), ThemeValue::Color("#f3ead6".into()));
        v.insert("accent".into(), ThemeValue::Color("#a3231b".into()));
        v.insert("space".into(), ThemeValue::Length("16px".into()));
        let t = frame_tokens(&v);
        assert!(t.contains("--site-bg: #f3ead6;"));
        assert!(t.contains("--site-link: #a3231b;"), "no `link`, so the accent");
        assert!(!t.contains("16px"));
        assert!(!t.contains("--site-text:"), "unset stays the frame's default");
        assert!(!t.contains("font-family"), "no font_body, no face: the frame keeps ours");
        v.insert("font_body".into(), font(&["Palatino Linotype", "serif"]));
        let t = frame_tokens(&v);
        assert!(t.contains("font-family: "), "the site's face reaches the frame as a declaration");
        assert!(t.contains("serif;") && !t.contains("--site-font"), "{t}");
    }
}
