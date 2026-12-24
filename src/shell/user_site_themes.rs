//! ⭐ **The person's site themes** (the Theme Editor's *Site themes*, operator 12-19 (f)) — kept in the tree at
//! `/{system}/app/entity-browser/site-themes/{name}` (`app_paths::user_site_theme_path`), written L1 like the
//! desktop themes beside them (`shell::user_themes`).
//!
//! A site theme is **an `app/theme` record and its sheet** (`APP-CONVENTION-THEME` §3): a title, its values, its
//! blocks, schemes and sheet refs, and the sheet's text — and **which theme it was started from** (`based_on`), which
//! supplies whatever the person has not written themselves ([`to_theme`]). The whole record is shown and edited as
//! CBOR diagnostic notation ([`to_diag`], [`from_diag`]; operator 12-20: *the record is CBOR, show it as CBOR*), and
//! the sheet as its own text.
//!
//! Three things use one: the Theme Editor (edit it), **Site appearance** (`site:{name}`: every page drawn in it,
//! [`reader_look`]) and the Site Editor (a site you made takes it, `domain::content_site::site_theme`).

use entity_entity::Entity;
use entity_sdk_site::theme::{core_form, Form, RawValue, Theme, THEME_TYPE};

use crate::adapters::entity::peers::Peers;
use crate::app_paths;
use crate::shell::user_themes::{theme_write, ThemeWrite};

/// Entity type of a kept site theme (our own record about one: not itself an `app/theme`).
pub const SITE_THEME_TYPE: &str = "app/state/site-theme";

/// One site theme as kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SiteThemeSpec {
    pub name: String,
    pub title: String,
    /// The theme it was started from (a `style-…` papers style, or a desktop theme's name).
    pub based_on: String,
    /// `(value name, as typed)`, in the order the editor shows them.
    pub values: Vec<(String, String)>,
    /// The rest of the record — blocks, schemes, default scheme, sheet refs — once the person has written it as
    /// text; `None`: the base's. Its own title and values are never read (the two fields above are).
    pub record: Option<Theme>,
    /// The sheet's text once the person has edited it; `None`: the base's.
    pub sheet: Option<String>,
}

pub fn spec_to_entity(spec: &SiteThemeSpec) -> Entity {
    let values: Vec<ciborium::Value> = spec
        .values
        .iter()
        .map(|(k, v)| ciborium::Value::Array(vec![ciborium::Value::Text(k.clone()), ciborium::Value::Text(v.clone())]))
        .collect();
    let mut pairs = vec![
        (ciborium::Value::Text("name".into()), ciborium::Value::Text(spec.name.clone())),
        (ciborium::Value::Text("title".into()), ciborium::Value::Text(spec.title.clone())),
        (ciborium::Value::Text("based_on".into()), ciborium::Value::Text(spec.based_on.clone())),
        (ciborium::Value::Text("values".into()), ciborium::Value::Array(values)),
    ];
    // The record nested as itself (a map), never as a byte string: a reader of the tree sees a theme.
    if let Some(r) = &spec.record {
        if let Ok(v) = ciborium::from_reader::<ciborium::Value, _>(r.to_entity().data.as_slice()) {
            pairs.push((ciborium::Value::Text("record".into()), v));
        }
    }
    if let Some(css) = &spec.sheet {
        pairs.push((ciborium::Value::Text("sheet".into()), ciborium::Value::Text(css.clone())));
    }
    Entity::new(SITE_THEME_TYPE, entity_ecf::to_ecf(&ciborium::Value::Map(pairs))).unwrap()
}

/// A nested record back into a [`Theme`] (the SDK's own reader, over its ECF bytes).
fn theme_of(v: &ciborium::Value) -> Option<Theme> {
    Entity::new(THEME_TYPE, entity_ecf::to_ecf(v)).ok().map(|e| Theme::from_entity(&e))
}

pub fn spec_from_entity(entity: &Entity) -> Option<SiteThemeSpec> {
    if entity.entity_type != SITE_THEME_TYPE {
        return None;
    }
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    let mut spec = SiteThemeSpec::default();
    for (k, v) in value.as_map()? {
        match k.as_text() {
            Some("name") => spec.name = v.as_text()?.to_string(),
            Some("title") => spec.title = v.as_text()?.to_string(),
            Some("based_on") => spec.based_on = v.as_text()?.to_string(),
            Some("values") => {
                for pair in v.as_array()? {
                    let [vk, vv] = pair.as_array()?.as_slice() else { return None };
                    spec.values.push((vk.as_text()?.to_string(), vv.as_text()?.to_string()));
                }
            }
            Some("record") => spec.record = theme_of(v),
            Some("sheet") => spec.sheet = v.as_text().map(str::to_string),
            _ => {}
        }
    }
    (!spec.name.is_empty()).then_some(spec)
}

/// A value as the editor shows it.
pub fn shown(raw: &RawValue) -> String {
    match raw {
        RawValue::Text(s) => s.clone(),
        RawValue::Number(n) => n.to_string(),
        RawValue::List(l) => l.join(", "),
        RawValue::Other => String::new(),
    }
}

/// A value as typed, back into the record's shape: a font is a list, a number is a number, the rest text. A theme's
/// own name (not a core one) is a number when it reads as one.
pub fn typed(name: &str, text: &str) -> RawValue {
    let text = text.trim();
    match core_form(name) {
        Some(Form::Font) => RawValue::List(crate::shell::views::theme_editor::preview::font_list(text)),
        Some(Form::Number) => text.parse().map(RawValue::Number).unwrap_or_else(|_| RawValue::Text(text.to_string())),
        Some(_) => RawValue::Text(text.to_string()),
        None => text.parse().map(RawValue::Number).unwrap_or_else(|_| RawValue::Text(text.to_string())),
    }
}

/// The values a new site theme starts with: the base's own, every core name first in the convention's order.
pub fn starting_values(base: &Theme) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = entity_sdk_site::theme::CORE
        .iter()
        .map(|(n, _)| (n.to_string(), base.values.get(*n).map(shown).unwrap_or_default()))
        .collect();
    for (k, v) in &base.values {
        if core_form(k).is_none() {
            out.push((k.clone(), shown(v)));
        }
    }
    out
}

/// ⭐ **The `app/theme` record this site theme is, and its compiled sheet** — what its base supplies, with what the
/// person wrote over it: their record (blocks, schemes, sheet refs) where they wrote one, their title, their values
/// (an empty one is unset), and their sheet's text where they edited it. The one reading every use takes.
pub fn to_theme(spec: &SiteThemeSpec) -> (Theme, Option<String>) {
    let (base, base_sheet) = crate::shell::views::theme_editor::preview::site_theme_for(&spec.based_on);
    let mut theme = match &spec.record {
        // Their record replaces the base's whole; its values are the list below, not the base's.
        Some(r) => Theme { title: String::new(), values: Default::default(), ..r.clone() },
        None => base,
    };
    theme.title = if spec.title.is_empty() { spec.name.clone() } else { spec.title.clone() };
    for (k, v) in &spec.values {
        if v.trim().is_empty() {
            theme.values.remove(k);
        } else {
            theme.values.insert(k.clone(), typed(k, v));
        }
    }
    let sheet = match &spec.sheet {
        Some(css) => crate::shell::views::theme_editor::preview::compile_css(&spec.based_on, css),
        None => base_sheet,
    };
    (theme, sheet)
}

/// The sheet's text as the editor shows it: theirs, else the base style's own (its `@import`s of the shared sheets
/// left as written), else empty — a theme with no sheet is drawn by its values alone.
pub fn sheet_text(spec: &SiteThemeSpec) -> String {
    spec.sheet.clone().unwrap_or_else(|| {
        crate::shell::views::theme_editor::preview::site_style(&spec.based_on).map(|s| s.sheet.to_string()).unwrap_or_default()
    })
}

/// ⭐ **The whole record as CBOR diagnostic notation** — the record a site carries, as text (operator 12-20).
pub fn to_diag(spec: &SiteThemeSpec) -> String {
    let (theme, _) = to_theme(spec);
    ciborium::from_reader::<ciborium::Value, _>(theme.to_entity().data.as_slice())
        .map(|v| crate::base::cbor_diag::to_diag(&v))
        .unwrap_or_default()
}

/// The record from its text: `spec` with the title, values and the rest of the record the text says. A value the
/// convention would ignore is kept as written (the record is kept as authored); the text must be a map.
pub fn from_diag(spec: &SiteThemeSpec, text: &str) -> Result<SiteThemeSpec, String> {
    let v = crate::base::cbor_diag::parse(text)?;
    if v.as_map().is_none() {
        return Err(crate::i18n::t("theme.site.text_not_map", &[]));
    }
    let theme = theme_of(&v).ok_or_else(|| crate::i18n::t("theme.site.text_not_map", &[]))?;
    let mut values: Vec<(String, String)> = entity_sdk_site::theme::CORE
        .iter()
        .filter_map(|(n, _)| theme.values.get(*n).map(|r| (n.to_string(), shown(r))))
        .collect();
    for (k, r) in &theme.values {
        if core_form(k).is_none() {
            values.push((k.clone(), shown(r)));
        }
    }
    Ok(SiteThemeSpec {
        title: theme.title.clone(),
        values,
        record: Some(Theme { title: String::new(), values: Default::default(), ..theme }),
        ..spec.clone()
    })
}

/// ⭐ **What the reader chose every site's pages be drawn in**, when *Site appearance* names a site theme — a papers
/// style (`style-…`) or one of their own (`site:{name}`): its record and compiled sheet, in place of the site's. `None`
/// for the site's own look, *Match the app theme*, or an app theme (those colour the frame only, as before). `peers`
/// reads their own; without one (the boot paint) only a style is known.
pub fn reader_look(mode: &str, peers: Option<&Peers>) -> Option<(Theme, Option<String>)> {
    if let Some(name) = crate::base::theme_tokens::own_site_theme(mode) {
        return read(peers?, name).map(|spec| to_theme(&spec));
    }
    crate::shell::views::theme_editor::preview::site_style(mode)
        .map(|_| crate::shell::views::theme_editor::preview::site_theme_for(mode))
}

/// Every kept site theme, by name. ⚠ A synchronous read: the Theme Editor subscribes the prefix (D27).
pub fn list(peers: &Peers) -> Vec<SiteThemeSpec> {
    let pid = peers.system_peer_id().to_string();
    let mut out: Vec<SiteThemeSpec> = peers
        .tree_listing(&pid, &app_paths::user_site_themes_prefix(app_paths::APP_ID, &pid))
        .into_iter()
        .filter_map(|e| peers.get_entity(&pid, &e.path))
        .filter_map(|e| spec_from_entity(&e))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// One kept site theme.
pub fn read(peers: &Peers, name: &str) -> Option<SiteThemeSpec> {
    let pid = peers.system_peer_id().to_string();
    peers.get_entity(&pid, &app_paths::user_site_theme_path(app_paths::APP_ID, &pid, name)).as_ref().and_then(spec_from_entity)
}

/// Keep a site theme (create or overwrite). The name is a desktop theme's kind of name.
#[cfg_attr(not(target_arch = "wasm32"), allow(clippy::let_unit_value, clippy::unit_arg))] // `ThemeWrite` is `()` off wasm
pub fn save(peers: &Peers, spec: &SiteThemeSpec) -> Result<ThemeWrite, String> {
    crate::base::theme_tokens::validate_theme_name(&spec.name)?;
    let pid = peers.system_peer_id().to_string();
    Ok(theme_write(peers, &pid, app_paths::user_site_theme_path(app_paths::APP_ID, &pid, &spec.name), Some(spec_to_entity(spec))))
}

/// Remove a kept site theme.
#[cfg_attr(not(target_arch = "wasm32"), allow(clippy::let_unit_value, clippy::unit_arg))] // `ThemeWrite` is `()` off wasm
pub fn delete(peers: &Peers, name: &str) -> ThemeWrite {
    let pid = peers.system_peer_id().to_string();
    theme_write(peers, &pid, app_paths::user_site_theme_path(app_paths::APP_ID, &pid, name), None)
}

// -- a site you made takes one ------------------------------------------------------------------------------------

/// Entity type of the Site Creator's choice for one site.
pub const CHOICE_TYPE: &str = "app/state/site-theme-choice";

/// The asset a site's own copy of its theme's sheet is kept as (`assets/theme.css`, what the record's sheet ref names).
pub const SITE_SHEET_ASSET: &str = "theme.css";

/// Which theme a site the person made takes: `""` (its own look — none), a style (`style-…`) or `site:{name}`.
pub fn site_choice(peers: &Peers, peer_id: &str, site_id: &str) -> String {
    peers
        .get_entity(peer_id, &app_paths::site_theme_choice_path(app_paths::APP_ID, peer_id, site_id))
        .filter(|e| e.entity_type == CHOICE_TYPE)
        .and_then(|e| ciborium::from_reader::<ciborium::Value, _>(e.data.as_slice()).ok())
        .and_then(|v| v.as_map().and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("theme")).and_then(|(_, v)| v.as_text().map(str::to_string))))
        .unwrap_or_default()
}

/// The theme a choice names: a style's, or one of the person's (read now). `None` for `""` or a theme since deleted.
pub fn chosen_look(peers: &Peers, choice: &str) -> Option<(Theme, Option<String>)> {
    if choice.is_empty() {
        return None;
    }
    reader_look(choice, Some(peers))
}

/// ⭐ **Give a site the person made the theme `choice`** (operator 12-20: *just make it so you can select the theme*):
/// the site then CARRIES it, as any site does (`APP-CONVENTION-THEME` §6.2) — the `app/theme` record beside its
/// manifest, its compiled sheet as the asset `assets/theme.css` the record names, and the manifest's `theme` naming the
/// record. So it is drawn in it here, published with it, and read by any renderer. `""` takes it off (the record and
/// the sheet stay until a publish's clean; the manifest no longer names them). Our record of the choice is kept so the
/// Site Creator shows it and a later edit of the theme reaches the site ([`refresh_sites_using`]).
pub fn apply_to_site(peers: &Peers, peer_id: &str, site_id: &str, choice: &str) -> Result<(), String> {
    let look = chosen_look(peers, choice);
    if !choice.is_empty() && look.is_none() {
        return Err(crate::i18n::t("siteeditor.theme_unknown", &[("theme", choice)]));
    }
    write_look(peers, peer_id, site_id, choice, look)
}

/// The writes of [`apply_to_site`], for a look already in hand.
fn write_look(peers: &Peers, peer_id: &str, site_id: &str, choice: &str, look: Option<(Theme, Option<String>)>) -> Result<(), String> {
    use crate::domain::content_site::paths;
    let manifest_path = paths::manifest_path(peer_id, site_id);
    if !peers.has_entity(peer_id, &manifest_path) {
        return Err(crate::i18n::t("siteeditor.theme_no_site", &[("site_id", site_id)]));
    }
    let names_record = look.is_some();
    if let Some((mut theme, sheet)) = look {
        theme.sheets.clear();
        if let Some(css) = sheet {
            peers.seed_write(
                peer_id,
                paths::asset_path(peer_id, site_id, SITE_SHEET_ASSET),
                entity_sdk_site::site_format::SiteAsset::inline(entity_sdk_site::theme::CSS_MEDIA_TYPE, css.into_bytes()).to_entity(),
            );
            theme.sheets.push(entity_sdk_site::theme::SheetRef {
                media_type: entity_sdk_site::theme::CSS_MEDIA_TYPE.to_string(),
                href: format!("assets/{SITE_SHEET_ASSET}"),
            });
        }
        peers.seed_write(peer_id, paths::theme_path(peer_id, site_id), theme.to_entity());
    }
    // The manifest is an edit of the person's own site: read-modify-write bound to what is there now (B-178).
    peers.rewrite(peer_id, manifest_path, move |now| {
        let mut m = entity_sdk_site::site_format::SiteManifest::from_entity(now?);
        m.theme = names_record.then(|| "/theme".to_string()); // i18n-ignore — the record's site-relative link (paths::THEME_LINK)
        Some(m.to_entity())
    });
    let data = entity_ecf::to_ecf(&ciborium::Value::Map(vec![(ciborium::Value::Text("theme".into()), ciborium::Value::Text(choice.to_string()))]));
    peers.seed_write(peer_id, app_paths::site_theme_choice_path(app_paths::APP_ID, peer_id, site_id), Entity::new(CHOICE_TYPE, data).unwrap());
    Ok(())
}

/// Every site of `peer_id` that took the site theme `spec`, given it again as `spec` now is — after the theme is
/// edited, so the site shows the edit (the site carries a copy: that is what it publishes). From the spec in hand,
/// never a read of it: the theme's own write may not be on disk yet.
pub fn refresh_sites_using(peers: &Peers, peer_id: &str, spec: &SiteThemeSpec) {
    let want = format!("{}{}", crate::base::theme_tokens::OWN_SITE_THEME_PREFIX, spec.name);
    for e in peers.tree_listing(peer_id, &app_paths::site_theme_choices_prefix(app_paths::APP_ID, peer_id)) {
        let Some(site) = e.path.rsplit('/').next().filter(|s| !s.is_empty()) else { continue };
        if site_choice(peers, peer_id, site) == want {
            if let Err(reason) = write_look(peers, peer_id, site, &want, Some(to_theme(spec))) {
                tracing::warn!(site, %reason, "a site that takes this theme was not refreshed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> SiteThemeSpec {
        SiteThemeSpec {
            name: "my-rubric".into(),
            title: "My rubric".into(),
            based_on: "style-rubric".into(),
            values: vec![("accent".into(), "#112233".into()), ("font_body".into(), "Georgia, serif".into()), ("type_scale".into(), "1.3".into())],
            ..Default::default()
        }
    }

    #[test]
    fn a_site_theme_round_trips_and_is_its_base_with_the_persons_values() {
        let s = spec();
        assert_eq!(spec_from_entity(&spec_to_entity(&s)), Some(s.clone()));
        let (theme, sheet) = to_theme(&s);
        assert!(sheet.is_some(), "a theme started from a style keeps its sheet");
        assert_eq!(theme.title, "My rubric");
        assert_eq!(theme.values.get("accent"), Some(&RawValue::Text("#112233".into())));
        assert_eq!(theme.values.get("font_body"), Some(&RawValue::List(vec!["Georgia".into(), "serif".into()])));
        assert_eq!(theme.values.get("type_scale"), Some(&RawValue::Number(1.3)));
        assert!(theme.blocks.contains_key("callout"), "the style's blocks are kept");
        assert!(sheet_text(&s).contains("@import"), "the style's own sheet text, as written");
    }

    /// ⭐ The whole record is diagnostic CBOR and reads back: blocks, sheet refs and values — and a block written in
    /// the text is kept, and drawn.
    #[test]
    fn the_whole_record_is_text_and_reads_back() {
        let s = spec();
        let text = to_diag(&s);
        assert!(text.contains("\"blocks\"") && text.contains("\"sheets\"") && text.contains("\"#112233\""), "{text}");
        assert!(!text.contains("theme.json"), "{text}");
        let back = from_diag(&s, &text).expect("its own text reads back");
        assert_eq!(to_theme(&back).0, to_theme(&s).0, "the same record");
        let edited = text.replace("\"callout\": {", "\"note\": {\"surface\": \"#010203\"}, \"callout\": {");
        let back = from_diag(&s, &edited).unwrap();
        assert!(to_theme(&back).0.blocks.contains_key("note"), "{edited}");
        // It is kept, and read back from the tree.
        assert_eq!(spec_from_entity(&spec_to_entity(&back)), Some(back.clone()));
        assert!(from_diag(&s, "[1, 2]").is_err(), "a record is a map");
        assert!(from_diag(&s, "{\"title\": }").is_err());
    }

    /// The sheet the person edits is the one drawn; a style's and one's own are both confined by the SDK.
    #[test]
    fn an_edited_sheet_is_the_one_drawn() {
        let mut s = spec();
        s.sheet = Some("@import \"../base.css\";\nbody { outline: 3px solid red; }".into());
        let (_, sheet) = to_theme(&s);
        let sheet = sheet.expect("it compiles");
        assert!(sheet.contains("outline: 3px solid red"), "{sheet}");
        assert!(!sheet.contains("@import \"../base.css\""), "the shared sheet is inlined");
        assert_eq!(spec_from_entity(&spec_to_entity(&s)), Some(s));
    }

    /// ⭐ A site you made takes a site theme: it then carries the record, the compiled sheet as its asset, and a
    /// manifest naming it — so the resolver's own read draws it — and taking it off leaves the manifest naming none.
    #[tokio::test]
    async fn a_site_you_made_takes_a_site_theme_and_carries_it() {
        use crate::domain::content_site::paths;
        let peers = Peers::new_direct();
        let pid = peers.system_peer_id().to_string();
        let manifest = entity_sdk_site::site_format::SiteManifest::new("blog", "Blog", "index", vec![]);
        peers.seed_write(&pid, paths::manifest_path(&pid, "blog"), manifest.to_entity());
        let mut mine = spec();
        mine.sheet = Some("body { outline: 1px dotted; }".into());
        save(&peers, &mine).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        apply_to_site(&peers, &pid, "blog", "site:my-rubric").unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert_eq!(site_choice(&peers, &pid, "blog"), "site:my-rubric");
        let m = entity_sdk_site::site_format::SiteManifest::from_entity(&peers.get_entity(&pid, &paths::manifest_path(&pid, "blog")).unwrap());
        let look = entity_sdk_site::web::site_look(&m, &paths::site_prefix(&pid, "blog"), &|p| peers.get_entity(&pid, p))
            .expect("the site carries a theme the convention's own reader finds");
        assert_eq!(look.theme.title, "My rubric");
        assert!(look.sheet.as_deref().is_some_and(|s| s.contains("outline: 1px dotted")), "its sheet: {:?}", look.report);

        // An edit of the theme reaches the site.
        mine.values.push(("accent".into(), "#445566".into()));
        mine.values.retain(|(k, v)| k != "accent" || v == "#445566");
        save(&peers, &mine).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        refresh_sites_using(&peers, &pid, &mine);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let t = Theme::from_entity(&peers.get_entity(&pid, &paths::theme_path(&pid, "blog")).unwrap());
        assert_eq!(t.values.get("accent"), Some(&RawValue::Text("#445566".into())));

        apply_to_site(&peers, &pid, "blog", "").unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let m = entity_sdk_site::site_format::SiteManifest::from_entity(&peers.get_entity(&pid, &paths::manifest_path(&pid, "blog")).unwrap());
        assert!(m.theme.is_none());
        assert!(apply_to_site(&peers, &pid, "blog", "site:gone").is_err(), "a theme that is not kept is refused");
        assert!(apply_to_site(&peers, &pid, "nope", "style-rubric").is_err(), "a site that is not there is refused");
    }

    /// *Site appearance* naming a style or one of yours draws the page in it; an app theme does not.
    #[tokio::test]
    async fn the_readers_choice_is_a_site_theme_or_nothing() {
        let peers = Peers::new_direct();
        assert!(reader_look("site", Some(&peers)).is_none());
        assert!(reader_look("dark", Some(&peers)).is_none(), "an app theme colours the frame only");
        let (t, sheet) = reader_look("style-rubric", None).expect("a style is known without a peer");
        assert!(sheet.is_some() && !t.values.is_empty());
        assert!(reader_look("site:my-rubric", Some(&peers)).is_none(), "not kept yet");
        save(&peers, &spec()).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let (t, _) = reader_look("site:my-rubric", Some(&peers)).expect("kept");
        assert_eq!(t.title, "My rubric");
    }

    #[tokio::test]
    async fn save_list_and_delete_are_writes_under_the_prefix() {
        let peers = Peers::new_direct();
        let s = spec();
        save(&peers, &s).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert_eq!(list(&peers), vec![s.clone()]);
        assert!(save(&peers, &SiteThemeSpec { name: "Bad Name".into(), ..s.clone() }).is_err(), "a name is validated");
        delete(&peers, &s.name);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(list(&peers).is_empty());
    }
}
