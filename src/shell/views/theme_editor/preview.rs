//! ⭐ **What a theme looks like** — the Theme Editor's two samples (operator 12-19 (f): *"I'm not even really sure what
//! these site themes look like … make the desktop themes, make site themes, and also view the themes"*).
//!
//! - **As a site**: a sample page through the same road a themed site takes (`APP-CONVENTION-THEME` §4.3) — the
//!   page body laid out by `entity_sdk_site::blocks`, the theme's values layered over this renderer's own
//!   (`web::value_layer`), and the theme's sheet confined by the SDK's own `web::compile_sheet` — mounted as its
//!   own document (`web::PageDocument`, no scripts, nothing fetched). A papers style is shown with **its own
//!   record and sheet** (`base::site_styles`), so its decoration is what you see; any other theme is shown by its
//!   colours and fonts alone ([`site_values_from_desktop`]), over this renderer's page look.
//! - **As the app**: the desktop theme's tokens as CSS custom properties, set on a sample window only
//!   ([`desktop_vars_style`]), so looking at a theme never recolours the app around it.
//!
//! Pure: a native test holds every theme to producing a document.

use std::collections::BTreeMap;

use entity_sdk_site::theme::{RawValue, Theme};
use entity_sdk_site::web;

use crate::base::site_styles::{SHARED_SHEETS, SITE_STYLES};
use crate::base::theme_tokens;

/// The sample page: what most sites hold, and one block (`callout`) a style may give its own look.
pub const SAMPLE_PAGE: &str = "\
# A sample page

This is how a page of a site looks in this theme: a paragraph of body text with a [link](#), some *emphasis*,
some **strong** words and a bit of `inline code`.

## A section

- A list item
- Another, with a [second link](#)

> A quotation, set apart from the text around it.

::: callout
A callout block — a style may give it a look of its own.
:::

### A table

| Name | Value |
|------|-------|
| One  | 1     |
| Two  | 2     |

```
code in a block
```
";

/// A papers style's record and sheet, by its app theme name (`style-…`).
pub fn site_style(name: &str) -> Option<&'static crate::base::site_styles::SiteStyle> {
    SITE_STYLES.iter().find(|s| s.name == name)
}

/// The style's sheet, confined by the SDK (its `@import`s of `../base.css` and `../intensity.css` inlined,
/// anything else neutralised). `None` when it does not compile.
pub fn compiled_sheet(style: &crate::base::site_styles::SiteStyle) -> Option<String> {
    compile_css(style.name, style.sheet)
}

/// A sheet's text, written as a style's own `theme.css` (`style` names the style, so its `@import`s of the shared
/// sheets resolve as they do for the style), confined by the SDK. What a site theme's edited sheet compiles through.
pub fn compile_css(style: &str, css: &str) -> Option<String> {
    let dir = style.strip_prefix("style-").unwrap_or(style);
    let dir = if dir.is_empty() || dir.contains('/') { "own" } else { dir };
    let path = format!("{dir}/theme.css");
    let lookup = |p: &str| -> Option<(String, Vec<u8>)> {
        if p == path {
            return Some(("text/css".into(), css.as_bytes().to_vec()));
        }
        SHARED_SHEETS.iter().find(|(n, _)| *n == p).map(|(_, css)| ("text/css".into(), css.as_bytes().to_vec()))
    };
    let mut report = web::SheetReport::default();
    web::compile_sheet(&path, &lookup, &mut report)
}

/// A desktop theme's colours and fonts as site values — what a theme that is not a site style looks like as a
/// site. The mapping is ours: the app's base is the page, its raised surface the site's surface.
pub fn site_values_from_desktop(theme: &theme_tokens::Theme) -> BTreeMap<String, RawValue> {
    let get = |k: &str| theme.vars.iter().find(|(t, _)| *t == k).map(|(_, v)| v.to_string());
    let mut out = BTreeMap::new();
    for (name, token) in [
        ("background", "--bg"),
        ("surface", "--surface"),
        ("text", "--text"),
        ("text_muted", "--text-dim"),
        ("border", "--border-strong"),
        ("accent", "--accent"),
        ("on_accent", "--accent-text"),
        ("link", "--accent"),
    ] {
        if let Some(v) = get(token) {
            out.insert(name.to_string(), RawValue::Text(v));
        }
    }
    for (name, token) in [("font_body", "--font-ui"), ("font_heading", "--font-ui"), ("font_mono", "--font-mono")] {
        if let Some(v) = get(token) {
            out.insert(name.to_string(), RawValue::List(font_list(&v)));
        }
    }
    out
}

/// `"'Iowan Old Style', Georgia, serif"` → its names.
pub fn font_list(css: &str) -> Vec<String> {
    css.split(',').map(|f| f.trim().trim_matches(|c| c == '\'' || c == '"').to_string()).filter(|f| !f.is_empty()).collect()
}

/// The theme record and sheet a site in the theme `name` would carry: a papers style's own, or a desktop theme's
/// colours with no sheet.
pub fn site_theme_for(name: &str) -> (Theme, Option<String>) {
    if let Some(style) = site_style(name) {
        if let Ok(theme) = Theme::from_json(style.theme_json) {
            return (theme, compiled_sheet(style));
        }
    }
    let t = theme_tokens::lookup(name);
    (Theme { title: t.label.to_string(), values: site_values_from_desktop(t), ..Theme::default() }, None)
}

/// ⭐ **The sample page as its own document**, in `theme` with `sheet` (or this renderer's page look).
pub fn site_document(theme: &Theme, sheet: Option<&str>) -> String {
    use entity_sdk_site::blocks;
    let parsed = blocks::parse(SAMPLE_PAGE);
    let defs = BTreeMap::new();
    let body = blocks::project(&parsed, &mut |md| crate::domain::content_site::render::markdown_to_html(md), &defs, true);
    let values = web::value_layer(theme, &crate::base::site_look::renderer_values(), &parsed, &defs);
    web::PageDocument {
        lang: "en",
        title: &theme.title,
        values_css: &values,
        sheet_css: sheet.unwrap_or(crate::base::site_look::RENDERER_PAGE_CSS),
        body_html: &body,
        csp: web::PAGE_CSP,
        links_to_top: false,
    }
    .render()
}

/// The desktop theme's tokens as one inline `style` — set on a sample window, every descendant that reads
/// `var(--token, …)` takes the theme's value, and nothing outside it changes.
pub fn desktop_vars_style(theme: &theme_tokens::Theme) -> String {
    let mut s = String::new();
    for (k, v) in theme.vars {
        s.push_str(k);
        s.push(':');
        s.push_str(v);
        s.push(';');
    }
    s
}

/// The few colours a gallery card shows, in order: base, surface, text, accent.
pub fn swatches(theme: &theme_tokens::Theme) -> Vec<String> {
    ["--bg", "--surface", "--text", "--accent"]
        .iter()
        .filter_map(|k| theme.vars.iter().find(|(t, _)| t == k).map(|(_, v)| v.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every theme the gallery lists makes a sample page, and every papers style brings its own sheet.
    #[test]
    fn every_theme_makes_a_site_document_and_every_style_its_sheet() {
        for t in theme_tokens::all_themes() {
            let (theme, sheet) = site_theme_for(t.name);
            let doc = site_document(&theme, sheet.as_deref());
            assert!(doc.contains("A sample page"), "{}: no sample body", t.name);
            assert!(doc.contains("--background"), "{}: no values layer", t.name);
            if t.name.starts_with("style-") {
                let sheet = sheet.unwrap_or_else(|| panic!("{}: its sheet did not compile", t.name));
                assert!(!sheet.contains("@import \"../base.css\""), "{}: the shared sheet was not inlined", t.name);
            }
        }
        assert_eq!(SITE_STYLES.len(), crate::base::theme_styles::STYLE_THEMES.len(), "a style with no record, or the reverse");
    }

    #[test]
    fn a_desktop_theme_reads_as_a_site_by_its_colours() {
        let v = site_values_from_desktop(&theme_tokens::DARK);
        let bg = theme_tokens::DARK.vars.iter().find(|(k, _)| *k == "--bg").map(|(_, v)| v.to_string()).unwrap();
        assert_eq!(v.get("background"), Some(&RawValue::Text(bg)));
        assert_eq!(font_list("'Iowan Old Style', Georgia, serif"), vec!["Iowan Old Style", "Georgia", "serif"]);
    }
}
