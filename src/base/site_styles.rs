//! **Generated** by `tools/derive-style-themes.py` from `entity-system-papers` `render/themes/`
//! @ `ce55e1f` — do not edit; re-run the tool. Each style's own `app/theme` record and sheet, byte for
//! byte (`vendor/papers-site-styles/`), so a style can be shown as the site it was made for.
//! i18n-ignore-file

/// One site style: its app theme's name (`theme_styles`), its record and its sheet.
pub struct SiteStyle {
    pub name: &'static str,
    pub theme_json: &'static str,
    pub sheet: &'static str,
}

/// The sheets every style imports, by their path beside the styles (`../base.css` from a style).
pub const SHARED_SHEETS: &[(&str, &str)] = &[
    ("base.css", include_str!("../../vendor/papers-site-styles/base.css")),
    ("intensity.css", include_str!("../../vendor/papers-site-styles/intensity.css")),
];

pub const SITE_STYLES: &[SiteStyle] = &[
    SiteStyle {
        name: "style-academia",
        theme_json: include_str!("../../vendor/papers-site-styles/academia/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/academia/theme.css"),
    },
    SiteStyle {
        name: "style-academic",
        theme_json: include_str!("../../vendor/papers-site-styles/academic/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/academic/theme.css"),
    },
    SiteStyle {
        name: "style-aero",
        theme_json: include_str!("../../vendor/papers-site-styles/aero/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/aero/theme.css"),
    },
    SiteStyle {
        name: "style-aurora",
        theme_json: include_str!("../../vendor/papers-site-styles/aurora/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/aurora/theme.css"),
    },
    SiteStyle {
        name: "style-bauhaus",
        theme_json: include_str!("../../vendor/papers-site-styles/bauhaus/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/bauhaus/theme.css"),
    },
    SiteStyle {
        name: "style-bento",
        theme_json: include_str!("../../vendor/papers-site-styles/bento/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/bento/theme.css"),
    },
    SiteStyle {
        name: "style-brutal",
        theme_json: include_str!("../../vendor/papers-site-styles/brutal/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/brutal/theme.css"),
    },
    SiteStyle {
        name: "style-construction",
        theme_json: include_str!("../../vendor/papers-site-styles/construction/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/construction/theme.css"),
    },
    SiteStyle {
        name: "style-cyberpunk",
        theme_json: include_str!("../../vendor/papers-site-styles/cyberpunk/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/cyberpunk/theme.css"),
    },
    SiteStyle {
        name: "style-deco",
        theme_json: include_str!("../../vendor/papers-site-styles/deco/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/deco/theme.css"),
    },
    SiteStyle {
        name: "style-desktop",
        theme_json: include_str!("../../vendor/papers-site-styles/desktop/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/desktop/theme.css"),
    },
    SiteStyle {
        name: "style-destijl",
        theme_json: include_str!("../../vendor/papers-site-styles/destijl/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/destijl/theme.css"),
    },
    SiteStyle {
        name: "style-editorial",
        theme_json: include_str!("../../vendor/papers-site-styles/editorial/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/editorial/theme.css"),
    },
    SiteStyle {
        name: "style-glass",
        theme_json: include_str!("../../vendor/papers-site-styles/glass/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/glass/theme.css"),
    },
    SiteStyle {
        name: "style-gruvbox",
        theme_json: include_str!("../../vendor/papers-site-styles/gruvbox/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/gruvbox/theme.css"),
    },
    SiteStyle {
        name: "style-halftone",
        theme_json: include_str!("../../vendor/papers-site-styles/halftone/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/halftone/theme.css"),
    },
    SiteStyle {
        name: "style-industrial",
        theme_json: include_str!("../../vendor/papers-site-styles/industrial/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/industrial/theme.css"),
    },
    SiteStyle {
        name: "style-japandi",
        theme_json: include_str!("../../vendor/papers-site-styles/japandi/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/japandi/theme.css"),
    },
    SiteStyle {
        name: "style-loft",
        theme_json: include_str!("../../vendor/papers-site-styles/loft/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/loft/theme.css"),
    },
    SiteStyle {
        name: "style-manual",
        theme_json: include_str!("../../vendor/papers-site-styles/manual/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/manual/theme.css"),
    },
    SiteStyle {
        name: "style-memphis",
        theme_json: include_str!("../../vendor/papers-site-styles/memphis/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/memphis/theme.css"),
    },
    SiteStyle {
        name: "style-midcentury",
        theme_json: include_str!("../../vendor/papers-site-styles/midcentury/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/midcentury/theme.css"),
    },
    SiteStyle {
        name: "style-nocturne",
        theme_json: include_str!("../../vendor/papers-site-styles/nocturne/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/nocturne/theme.css"),
    },
    SiteStyle {
        name: "style-pipeworks",
        theme_json: include_str!("../../vendor/papers-site-styles/pipeworks/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/pipeworks/theme.css"),
    },
    SiteStyle {
        name: "style-pixel",
        theme_json: include_str!("../../vendor/papers-site-styles/pixel/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/pixel/theme.css"),
    },
    SiteStyle {
        name: "style-psychedelic",
        theme_json: include_str!("../../vendor/papers-site-styles/psychedelic/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/psychedelic/theme.css"),
    },
    SiteStyle {
        name: "style-riso",
        theme_json: include_str!("../../vendor/papers-site-styles/riso/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/riso/theme.css"),
    },
    SiteStyle {
        name: "style-rubric",
        theme_json: include_str!("../../vendor/papers-site-styles/rubric/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/rubric/theme.css"),
    },
    SiteStyle {
        name: "style-secession",
        theme_json: include_str!("../../vendor/papers-site-styles/secession/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/secession/theme.css"),
    },
    SiteStyle {
        name: "style-solarpunk",
        theme_json: include_str!("../../vendor/papers-site-styles/solarpunk/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/solarpunk/theme.css"),
    },
    SiteStyle {
        name: "style-swiss",
        theme_json: include_str!("../../vendor/papers-site-styles/swiss/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/swiss/theme.css"),
    },
    SiteStyle {
        name: "style-synthwave",
        theme_json: include_str!("../../vendor/papers-site-styles/synthwave/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/synthwave/theme.css"),
    },
    SiteStyle {
        name: "style-techgrid",
        theme_json: include_str!("../../vendor/papers-site-styles/techgrid/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/techgrid/theme.css"),
    },
    SiteStyle {
        name: "style-terminal",
        theme_json: include_str!("../../vendor/papers-site-styles/terminal/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/terminal/theme.css"),
    },
    SiteStyle {
        name: "style-xerox",
        theme_json: include_str!("../../vendor/papers-site-styles/xerox/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/xerox/theme.css"),
    },
    SiteStyle {
        name: "style-zine",
        theme_json: include_str!("../../vendor/papers-site-styles/zine/theme.json"),
        sheet: include_str!("../../vendor/papers-site-styles/zine/theme.css"),
    },
];
