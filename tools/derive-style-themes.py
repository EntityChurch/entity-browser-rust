#!/usr/bin/env python3
"""derive-style-themes — papers' site styles as app themes (`src/base/theme_styles.rs`).

usage: python3 -I tools/derive-style-themes.py <papers render/themes dir> <papers tip>

Each `<style>/theme.json` (an `app/theme` record, APP-CONVENTION-THEME §3) carries about nine core
colours; an app theme sets about forty tokens. Papers' `browser.py` is the rule that derives the
forty from the nine (OKLab; tested against our own twelve palettes, held-out error 5.5 against a
naive 9.1). This runs THEIR rule — imported from the directory given, never copied — and writes
the result as compiled built-ins, so the Appearance → Theme dropdown offers every style.

It also copies each style's own record and sheet (`theme.json`, `theme.css`, and the two sheets every one
imports, `base.css` and `intensity.css`) into `vendor/papers-site-styles/` and lists them in
`src/base/site_styles.rs`, so the Theme Editor can show a style as the SITE it was made for — the real
sheet, confined by the SDK's own `compile_sheet` — not only as the app colours derived from it.

The output is generated: re-run this to change it, never edit it by hand.
"""
import importlib.util
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "src", "base", "theme_styles.rs")
SITE_OUT = os.path.join(HERE, "..", "src", "base", "site_styles.rs")
VENDOR = os.path.join(HERE, "..", "vendor", "papers-site-styles")
SHARED = ("base.css", "intensity.css")
TOKENS = os.path.join(HERE, "..", "src", "base", "theme_tokens.rs")


def dark_keys():
    """DARK's token keys, in its order: every built-in carries exactly these (theme_tokens' test)."""
    import re
    src = open(TOKENS, encoding="utf-8").read()
    body = re.search(r"pub const DARK: Theme = Theme \{(.*?)\n\};", src, re.S).group(1)
    return re.findall(r'\("(--[a-z0-9-]+)",', body)

# The tokens the rule does not derive: the launcher-card tuning per ground, as our own palettes set it.
CARD = {
    "dark": [("--app-card-s", "70%"), ("--app-card-l", "68%"), ("--app-card-tint-s", "60%"),
             ("--app-card-tint-l", "55%"), ("--app-card-tint-a", "0.16")],
    "light": [("--app-card-s", "50%"), ("--app-card-l", "40%"), ("--app-card-tint-s", "45%"),
              ("--app-card-tint-l", "56%"), ("--app-card-tint-a", "0.15")],
}
GENERIC = {"serif", "sans-serif", "monospace", "system-ui", "ui-serif", "ui-sans-serif", "ui-monospace"}


def font(names):
    return ", ".join(n if n in GENERIC else f"'{n}'" for n in names)


def rust_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    root, tip = sys.argv[1], sys.argv[2]
    spec = importlib.util.spec_from_file_location("papers_browser", os.path.join(root, "browser.py"))
    browser = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(browser)

    out = [
        "//! **Generated** by `tools/derive-style-themes.py` from `entity-system-papers` `render/themes/`",
        f"//! @ `{tip}` — do not edit; re-run the tool. Papers' site styles as app themes: each style's",
        "//! core values through papers' own `browser.py` rule (the ~40 chrome tokens from ~9 colours),",
        "//! its body and mono faces as `--font-ui`/`--font-mono`. Listed after the hand-set palettes.",
        "",
        "use super::theme_tokens::Theme;",
        "",
        "pub const STYLE_THEMES: &[Theme] = &[",
    ]
    count = 0
    for d in sorted(os.listdir(root)):
        path = os.path.join(root, d, "theme.json")
        if not os.path.isfile(path):
            continue
        with open(path, encoding="utf-8") as f:
            theme = json.load(f)
        v = theme["values"]
        pal = browser.derive(v)
        scheme = "dark" if browser.oklab(v["background"])[0] < browser.oklab(v["text"])[0] else "light"
        pairs = list(pal.items()) + CARD[scheme]
        ui = v.get("font_ui") or v.get("font_body")
        pairs.append(("--font-ui", font(ui) if ui else "system-ui, -apple-system, sans-serif"))
        pairs.append(("--font-mono", font(v["font_mono"]) if v.get("font_mono") else "monospace"))
        pairs.append(("--fs-base", "14px"))
        have = dict(pairs)
        order = dark_keys()
        missing = [k for k in order if k not in have]
        if missing:
            sys.exit(f"derive-style-themes: {d} derives no value for {missing}")
        pairs = [(k, have[k]) for k in order]
        name = "style-" + d
        out.append("    Theme {")
        out.append(f"        name: {rust_str(name)},")
        out.append(f"        label: {rust_str(theme['title'])}, // i18n-ignore")
        out.append(f"        scheme: {rust_str(scheme)},")
        out.append("        vars: &[")
        for k, val in pairs:
            out.append(f"            ({rust_str(k)}, {rust_str(val)}),")
        out.append("        ],")
        out.append("    },")
        count += 1
    out.append("];")
    with open(OUT, "w", encoding="utf-8") as f:
        f.write("\n".join(out) + "\n")
    print(f"derive-style-themes: {count} styles → {os.path.relpath(OUT)}")
    vendor_site_styles(root, tip)


def vendor_site_styles(root, tip):
    """Each style's record and sheet, byte for byte, and the table that names them."""
    import shutil
    if os.path.isdir(VENDOR):
        shutil.rmtree(VENDOR)
    os.makedirs(VENDOR)
    with open(os.path.join(VENDOR, "VERSION"), "w", encoding="utf-8") as f:
        f.write(f"entity-system-papers render/themes @ {tip}\n"
                "Generated by tools/derive-style-themes.py; re-run it, never edit by hand.\n")
    for name in SHARED:
        shutil.copyfile(os.path.join(root, name), os.path.join(VENDOR, name))
    out = [
        "//! **Generated** by `tools/derive-style-themes.py` from `entity-system-papers` `render/themes/`",
        f"//! @ `{tip}` — do not edit; re-run the tool. Each style's own `app/theme` record and sheet, byte for",
        "//! byte (`vendor/papers-site-styles/`), so a style can be shown as the site it was made for.",
        "//! i18n-ignore-file",
        "",
        "/// One site style: its app theme's name (`theme_styles`), its record and its sheet.",
        "pub struct SiteStyle {",
        "    pub name: &'static str,",
        "    pub theme_json: &'static str,",
        "    pub sheet: &'static str,",
        "}",
        "",
        "/// The sheets every style imports, by their path beside the styles (`../base.css` from a style).",
        "pub const SHARED_SHEETS: &[(&str, &str)] = &[",
    ]
    for name in SHARED:
        out.append(f'    ("{name}", include_str!("../../vendor/papers-site-styles/{name}")),')
    out += ["];", "", "pub const SITE_STYLES: &[SiteStyle] = &["]
    count = 0
    for d in sorted(os.listdir(root)):
        src = os.path.join(root, d)
        if not os.path.isfile(os.path.join(src, "theme.json")) or not os.path.isfile(os.path.join(src, "theme.css")):
            continue
        os.makedirs(os.path.join(VENDOR, d))
        for f in ("theme.json", "theme.css"):
            shutil.copyfile(os.path.join(src, f), os.path.join(VENDOR, d, f))
        out.append("    SiteStyle {")
        out.append(f'        name: "style-{d}",')
        out.append(f'        theme_json: include_str!("../../vendor/papers-site-styles/{d}/theme.json"),')
        out.append(f'        sheet: include_str!("../../vendor/papers-site-styles/{d}/theme.css"),')
        out.append("    },")
        count += 1
    out.append("];")
    with open(SITE_OUT, "w", encoding="utf-8") as f:
        f.write("\n".join(out) + "\n")
    print(f"derive-style-themes: {count} site styles → {os.path.relpath(SITE_OUT)}, {os.path.relpath(VENDOR)}")


main()
