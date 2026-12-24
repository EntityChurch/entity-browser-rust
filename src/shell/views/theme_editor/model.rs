//! Theme Editor model — typed accessor over the editor's window state.
//!
//! Structural state only (which theme is loaded, last status, the draft
//! revision) lives in the tree at the standard per-window state path; the
//! edit buffers themselves live in DOM inputs (`data-token`) read at
//! preview/save time — a per-keystroke tree write would rebuild the window
//! and destroy focus (AGENTS gotcha). The themes being edited live in the
//! runtime registry (`theme_tokens`) + the tree (`user_themes`); this model
//! never mirrors them.

use std::cell::RefCell;

use entity_entity::Entity;

use crate::adapters::entity::peers::Peers;
use crate::base::theme_tokens::{self, UserThemeSpec};
use crate::shell::user_site_themes;
use crate::shell::user_themes;
use crate::shell::views::theme_editor::preview;
use crate::shell::windowing::window::WindowId;

/// Separator for multi-field packed action values (the repo convention).
pub const FIELD_SEP: char = '\x1f';

/// A *New theme from* value naming one of the person's own site themes (`site:{name}`). A theme name is
/// `a-z 0-9 -` only, so it can never collide with a registered theme's name.
pub const OWN_SITE_PREFIX: &str = "site:"; // i18n-ignore — option value prefix

/// Every registered theme for *New theme from*, the person's own first: last, they sat under 36 site styles and read
/// as missing (operator 12-20). A stable sort, so the rest keep the registry's order.
fn ordered_bases() -> Vec<&'static theme_tokens::Theme> {
    let mut all = theme_tokens::all_themes();
    let user = theme_tokens::user_theme_names();
    all.sort_by_key(|t| !user.contains(&t.name));
    all
}

/// The desktop theme the pane shows: the one named, else the first of the person's (the dropdown shows the first, so
/// the editor does — and Save and Delete act on it; operator 12-20: nothing showed until the dropdown was changed).
/// `""` when they have none.
fn shown_theme(editing: &str) -> String {
    let user = theme_tokens::user_theme_names();
    if !editing.is_empty() && theme_tokens::registered(editing).is_some() {
        return editing.to_string();
    }
    user.first().map(|n| n.to_string()).unwrap_or_default()
}

/// Persisted editor state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThemeEditorState {
    /// Name of the user theme loaded in the editor (`""` = none).
    pub editing: String,
    /// Last operation's outcome, shown in the status line (D13 — a refused
    /// delete or rejected save must say why, not silently no-op).
    pub status: String,
    /// Draft revision: bumped on every load/create/save/revert so the
    /// draft-tracked inputs get fresh field ids (stale drafts from the
    /// previous revision stop shadowing the re-initialized values).
    pub revision: u64,
    /// ⭐ Which pane is open (12-19 (f)): [`TAB_GALLERY`] (look at every theme), [`TAB_DESKTOP`] (the app's themes)
    /// or [`TAB_SITE`] (site themes). `""` is the gallery.
    pub tab: String,
    /// The theme the gallery shows (`""`: the app's current theme).
    pub look: String,
    /// The site theme loaded in *Site themes* (`""` = none).
    pub site_editing: String,
}

/// The gallery pane.
pub const TAB_GALLERY: &str = "gallery"; // i18n-ignore — state key
/// The desktop themes pane.
pub const TAB_DESKTOP: &str = "desktop"; // i18n-ignore — state key
/// The site themes pane.
pub const TAB_SITE: &str = "site"; // i18n-ignore — state key

/// Entity type of this window's persisted state. Window ids are reused across
/// a reload, so a foreign type's state can sit at this path — see
/// [`crate::shell::views::entity_tree::model::STATE_TYPE`] for the full reason.
///
/// Note the hyphen: this one predates the underscore convention the other
/// seven use, and the wire form is what is already on disk — do not "fix" it.
pub const STATE_TYPE: &str = "app/state/theme-editor";

impl ThemeEditorState {
    #[cfg(test)] // the round-trip gate; the window reads through `WindowState`
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        Self::decode(entity).unwrap_or_default()
    }

    /// `None` when the body is not a map: ours, but it does not decode.
    fn decode(entity: &Entity) -> Option<Self> {
        let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let map = value.as_map()?;
        let mut state = Self::default();
        for (k, v) in map {
            match k.as_text() {
                Some("editing") => {
                    if let Some(s) = v.as_text() {
                        state.editing = s.to_string();
                    }
                }
                Some("status") => {
                    if let Some(s) = v.as_text() {
                        state.status = s.to_string();
                    }
                }
                Some("revision") => {
                    if let Some(n) = v.as_integer() {
                        state.revision = u64::try_from(n).unwrap_or(0);
                    }
                }
                Some("tab") => {
                    if let Some(s) = v.as_text() {
                        state.tab = s.to_string();
                    }
                }
                Some("look") => {
                    if let Some(s) = v.as_text() {
                        state.look = s.to_string();
                    }
                }
                Some("site_editing") => {
                    if let Some(s) = v.as_text() {
                        state.site_editing = s.to_string();
                    }
                }
                _ => {}
            }
        }
        Some(state)
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "editing" => entity_ecf::text(&self.editing),
            "status" => entity_ecf::text(&self.status),
            "revision" => ciborium::Value::Integer(self.revision.into()),
            "tab" => entity_ecf::text(&self.tab),
            "look" => entity_ecf::text(&self.look),
            "site_editing" => entity_ecf::text(&self.site_editing)
        });
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

impl crate::shell::windowing::window_state::StateRecord for ThemeEditorState {
    const ENTITY_TYPE: &'static str = STATE_TYPE;
    fn to_entity(&self) -> Entity {
        ThemeEditorState::to_entity(self)
    }
    fn from_entity(entity: &Entity) -> Option<Self> {
        Self::decode(entity)
    }
}

/// One dropdown choice.
#[derive(Debug, Clone)]
pub struct ThemeChoice {
    pub name: String,
    pub label: String,
    pub selected: bool,
}

/// A token group (the source-order sections of the palette).
#[derive(Debug, Clone)]
pub struct TokenGroup {
    pub title: &'static str,
    /// `(token, value)` rows, in theme order.
    pub rows: Vec<(String, String)>,
}

/// The loaded theme, materialized for the renderer.
#[derive(Debug, Clone)]
pub struct EditingTheme {
    /// Registered name (the render header shows `label`; actions resolve the
    /// name from window state — this field is for tests/consumers).
    #[allow(dead_code)]
    pub name: String,
    pub label: String,
    pub scheme: String,
    /// Referenced by the current chrome theme / site override — delete is
    /// disabled with the reason shown (never a dead button).
    pub in_use: bool,
    pub groups: Vec<TokenGroup>,
    /// Where it is kept: the record's full tree path (operator 12-20: *I don't know where these are saved*).
    pub kept_at: String,
}

/// Renderer-neutral output.
#[derive(Debug, Clone)]
pub struct ThemeEditorOutput {
    pub window_id: WindowId,
    pub status: String,
    pub revision: u64,
    /// User themes for the "Theme" loader dropdown (empty → empty state).
    pub user_themes: Vec<ThemeChoice>,
    /// All registered themes for the "New from" base dropdown.
    pub base_themes: Vec<ThemeChoice>,
    pub editing: Option<EditingTheme>,
    /// The open pane ([`TAB_GALLERY`] · [`TAB_DESKTOP`] · [`TAB_SITE`]).
    pub tab: &'static str,
    /// The gallery: every theme as a card, and the one it shows.
    pub gallery: Gallery,
    /// *Site themes*: the kept ones, and the one loaded.
    pub site: SitePane,
}

/// One theme in the gallery.
#[derive(Debug, Clone)]
pub struct GalleryCard {
    pub name: String,
    pub label: String,
    /// Base, surface, text, accent.
    pub swatches: Vec<String>,
    pub selected: bool,
}

/// The gallery pane.
#[derive(Debug, Clone)]
pub struct Gallery {
    /// Our hand-set palettes · papers' site styles · the person's own.
    pub builtin: Vec<GalleryCard>,
    pub styles: Vec<GalleryCard>,
    pub yours: Vec<GalleryCard>,
    /// The theme shown: its name, label, the tokens for the sample window and the sample page as a document.
    pub name: String,
    pub label: String,
    pub desktop_style: String,
    pub site_document: String,
    /// It is a papers style: its sheet is applied, so the page shows its decoration.
    pub has_sheet: bool,
}

/// The *Site themes* pane.
#[derive(Debug, Clone)]
pub struct SitePane {
    pub kept: Vec<ThemeChoice>,
    /// *New theme from*: the person's own site themes (`site:{name}`) first, then every registered theme.
    pub bases: Vec<ThemeChoice>,
    pub editing: Option<SiteEditing>,
}

/// The site theme loaded for editing.
#[derive(Debug, Clone)]
pub struct SiteEditing {
    pub name: String,
    pub title: String,
    /// The label of what it was started from.
    pub based_on_label: String,
    pub has_sheet: bool,
    pub values: Vec<(String, String)>,
    /// The sample page in it, as saved.
    pub document: String,
    /// ⭐ The whole record as CBOR diagnostic notation — what a site that takes it carries (operator 12-20).
    pub text: String,
    /// The sheet's text: theirs, or the base style's as written (empty: drawn by its values alone).
    pub sheet: String,
    /// The theme as kept: what a draft is drawn over.
    pub spec: user_site_themes::SiteThemeSpec,
    /// Where it is kept: the record's full tree path.
    pub kept_at: String,
}

/// Group a token into its editor section. The palette's source order keeps
/// sections contiguous, so the renderer emits one table per title change.
fn section_for(token: &str) -> &'static str {
    if token.starts_with("--font") || token.starts_with("--fs") {
        "theme.section_fonts"
    } else if token.starts_with("--status") {
        "theme.section_status"
    } else if token.starts_with("--peer") {
        "theme.section_peer_badges"
    } else if token.starts_with("--app-card") {
        "theme.section_app_cards"
    } else if token.starts_with("--accent") || token.starts_with("--btn") {
        "theme.section_accents"
    } else if token.starts_with("--border") {
        "theme.section_borders"
    } else if token.starts_with("--text") || token.starts_with("--title") {
        "theme.section_text"
    } else {
        "theme.section_surfaces"
    }
}

/// Title-case a theme name into a default label (`"deep-sea"` → `"Deep sea"`).
fn default_label(name: &str) -> String {
    let mut label = name.replace('-', " ");
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}

/// A name for a copy of `base` that `taken` does not hold: `rubric-copy`, `rubric-copy-2`, … (a style's `style-`
/// prefix dropped).
fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let stem = format!("{}-copy", base.strip_prefix("style-").unwrap_or(base));
    let stem: String = stem.chars().take(32).collect();
    if !taken(&stem) {
        return stem;
    }
    (2..).map(|n| format!("{stem}-{n}")).find(|n| !taken(n)).unwrap_or(stem)
}

/// Theme Editor model — stateless typed accessor (settings-model pattern).
#[derive(Debug)]
pub struct ThemeEditorModel {
    window_id: WindowId,
    peer_id: String,
    /// The write behind the status line, **paired with the status it is
    /// about**: drawn only while that status is still the one shown
    /// (`DESIGN-2026-11-16-b` §1b). In memory, never in the tree state — a
    /// status rewrite would bump the revision and reset the drafts.
    saved: RefCell<Option<(String, crate::shell::monitor::save_ack::Tracked)>>,
    /// Marks the window dirty when a save reaches the disk.
    wake: RefCell<Option<crate::adapters::entity::window_watch::DirtyFlag>>,
}

impl ThemeEditorModel {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self { window_id, peer_id, saved: RefCell::new(None), wake: RefCell::new(None) }
    }

    /// What marks the window dirty when a save reaches the disk.
    pub fn set_wake(&self, wake: crate::adapters::entity::window_watch::DirtyFlag) {
        *self.wake.borrow_mut() = Some(wake);
    }

    /// Show `status` once `write` is kept; *Saving…* until then.
    fn follow(&self, status: String, write: user_themes::ThemeWrite) {
        #[cfg(target_arch = "wasm32")]
        if let Some(put) = write {
            match self.wake.borrow().clone() {
                Some(wake) => {
                    let t = crate::shell::monitor::save_ack::track_saved(put, wake);
                    *self.saved.borrow_mut() = Some((status, t));
                }
                None => wasm_bindgen_futures::spawn_local(async move {
                    let _ = put.await;
                }),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (status, write);
    }

    /// This window's state in the tree (`window_state::WindowState`): the render reads it, and every
    /// change is a read-modify-write bound to what was read.
    pub fn state(&self) -> crate::shell::windowing::window_state::WindowState<ThemeEditorState> {
        crate::shell::windowing::window_state::WindowState::for_window(&self.peer_id, self.window_id)
    }

    fn read_state(&self, peers: &Peers) -> ThemeEditorState {
        self.state().read_or_default(peers)
    }

    /// Transition to a new (editing, status) pair, bumping the revision so
    /// the renderer re-initializes the draft inputs.
    ///
    /// ⛔ The revision is bumped over what is in the tree NOW, never over a read taken earlier: this
    /// was a sync read (a default on a body not read yet after a reload, AP96) and an unbound write.
    /// `editing` and `status` are the caller's (what the person acted on), so they are assigned.
    /// A state still being read is read first, and the click applied to it (`WindowState::update`).
    fn transition(&self, peers: &Peers, editing: String, status: String) {
        self.state().update(peers, move |state| {
            state.editing = editing.clone();
            state.status = status.clone();
            state.revision += 1;
        });
    }

    // -- Actions --

    pub fn load_theme(&self, name: &str, peers: &Peers) {
        self.transition(peers, name.to_string(), String::new());
    }

    /// Open a pane. Leaving the desktop pane puts back whatever its live preview recoloured.
    pub fn set_tab(&self, tab: &str, peers: &Peers) {
        let tab = match tab {
            TAB_DESKTOP | TAB_SITE => tab.to_string(),
            _ => TAB_GALLERY.to_string(),
        };
        theme_tokens::reinstall_current();
        self.state().update(peers, move |s| s.tab = tab.clone());
    }

    /// The gallery shows `name`.
    pub fn look_at(&self, name: &str, peers: &Peers) {
        let name = name.to_string();
        self.state().update(peers, move |s| s.look = name.clone());
    }

    /// *Use this theme*: it becomes the app theme, as choosing it in Settings → Appearance does (operator 12-20:
    /// *Try* read as if it changed the setting; now there is a button that does).
    pub fn use_theme(&self, name: &str, peers: &Peers) {
        let Some(t) = theme_tokens::registered(name) else { return };
        crate::shell::views::settings::model::set_app_theme(peers, &self.peer_id, name);
        let said = crate::i18n::t("theme.status_using", &[("name", &theme_tokens::display_label(t))]);
        self.state().update(peers, move |s| s.status = said.clone());
    }

    /// *Preview on the app*: the whole app in `name` until *Put my theme back* (nothing is saved).
    pub fn try_theme(&self, name: &str, peers: &Peers) {
        let Some(t) = theme_tokens::registered(name) else { return };
        #[cfg(target_arch = "wasm32")]
        {
            let vars: Vec<(String, String)> = t.vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            theme_tokens::install_preview(t.scheme, &vars);
        }
        let said = crate::i18n::t("theme.status_trying", &[("name", &theme_tokens::display_label(t))]);
        self.state().update(peers, move |s| s.status = said.clone());
    }

    /// *Put my theme back*.
    pub fn untry(&self, peers: &Peers) {
        theme_tokens::reinstall_current();
        self.state().update(peers, |s| s.status = String::new());
    }

    /// *Edit a copy as a desktop theme*: a new desktop theme from `base`, opened in the desktop pane.
    pub fn copy_as_desktop(&self, base: &str, peers: &Peers) {
        let name = free_name(base, |n| theme_tokens::registered(n).is_some());
        self.create_theme(&format!("{base}{FIELD_SEP}{name}"), peers);
        self.state().update(peers, |s| s.tab = TAB_DESKTOP.to_string());
    }

    /// *Edit a copy as a site theme* / *Create* in the site pane: `value` = `base\x1fname`.
    pub fn create_site(&self, value: &str, peers: &Peers) {
        let (base, name) = value.split_once(FIELD_SEP).unwrap_or((value, ""));
        let name = name.trim().to_ascii_lowercase().replace(' ', "-");
        // From one of the person's own site themes (`site:{name}`): its values as they typed them, and what IT was
        // started from, so a style's sheet carries over (operator 12-20: a theme you made could not be forked).
        let own = base.strip_prefix(OWN_SITE_PREFIX).and_then(|n| user_site_themes::read(peers, n));
        let spec = match own {
            Some(src) => user_site_themes::SiteThemeSpec {
                name: name.clone(),
                title: default_label(&name),
                based_on: src.based_on,
                values: src.values,
                record: src.record,
                sheet: src.sheet,
            },
            None => {
                let (theme, _) = crate::shell::views::theme_editor::preview::site_theme_for(base);
                user_site_themes::SiteThemeSpec {
                    name: name.clone(),
                    title: default_label(&name),
                    based_on: base.to_string(),
                    values: user_site_themes::starting_values(&theme),
                    ..Default::default()
                }
            }
        };
        // ⛔ The write is a future that must be driven (`ThemeWrite`): `follow` drives it and says *Saving…* until
        // it is kept. Dropped, it never ran on the browser (the first cut's e2e: *Created*, and nothing listed).
        let (ok, said) = match user_site_themes::save(peers, &spec) {
            Ok(write) => {
                let said = crate::i18n::t("theme.status_created", &[("name", &name)]);
                self.follow(said.clone(), write);
                (true, said)
            }
            Err(reason) => (false, reason),
        };
        self.state().update(peers, move |s| {
            s.tab = TAB_SITE.to_string();
            if ok {
                s.site_editing = name.clone();
            }
            s.status = said.clone();
            s.revision += 1;
        });
    }

    /// *Edit a copy as a site theme* from the gallery: a free name from the base's.
    pub fn copy_as_site(&self, base: &str, peers: &Peers) {
        let kept = user_site_themes::list(peers);
        let name = free_name(base, |n| kept.iter().any(|k| k.name == n));
        self.create_site(&format!("{base}{FIELD_SEP}{name}"), peers);
    }

    pub fn load_site(&self, name: &str, peers: &Peers) {
        let name = name.to_string();
        self.state().update(peers, move |s| {
            s.site_editing = name.clone();
            s.status = String::new();
            s.revision += 1;
        });
    }

    /// `value` = `title\x1fsheet\x1fname=value\x1f…` (the loaded site theme's name comes from state). The sheet
    /// is kept as theirs only when it differs from the base's, so an untouched one follows its style.
    pub fn save_site(&self, value: &str, peers: &Peers) {
        let state = self.read_state(peers);
        let Some(mut spec) = self.loaded_site(peers, &state.site_editing) else { return };
        let mut parts = value.split(FIELD_SEP);
        spec.title = parts.next().unwrap_or("").trim().to_string();
        let sheet = parts.next().unwrap_or("").to_string();
        if sheet != user_site_themes::sheet_text(&spec) {
            spec.sheet = Some(sheet);
        }
        spec.values = parts.filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
        self.keep_site(peers, spec);
    }

    /// *Save the text*: the whole record from its diagnostic notation. A mistake is said where it is, and nothing is
    /// kept.
    pub fn save_site_text(&self, text: &str, peers: &Peers) {
        let state = self.read_state(peers);
        let Some(spec) = self.loaded_site(peers, &state.site_editing) else { return };
        match user_site_themes::from_diag(&spec, text) {
            Ok(spec) => self.keep_site(peers, spec),
            Err(reason) => {
                self.state().update(peers, move |s| s.status = reason.clone());
            }
        }
    }

    /// The site theme the pane shows: the one named, else the first kept (the pane opens on it, so the dropdown and
    /// the editor never disagree — operator 12-20: *it doesn't show until you change the dropdown*).
    fn loaded_site(&self, peers: &Peers, name: &str) -> Option<user_site_themes::SiteThemeSpec> {
        user_site_themes::read(peers, name).or_else(|| user_site_themes::list(peers).into_iter().next())
    }

    fn keep_site(&self, peers: &Peers, spec: user_site_themes::SiteThemeSpec) {
        let name = spec.name.clone();
        let said = match user_site_themes::save(peers, &spec) {
            Ok(write) => {
                // A site that took this theme carries a copy: give it the edit.
                user_site_themes::refresh_sites_using(peers, &self.peer_id, &spec);
                let said = crate::i18n::t("theme.status_saved", &[("name", &spec.name)]);
                self.follow(said.clone(), write);
                said
            }
            Err(reason) => reason,
        };
        self.state().update(peers, move |s| {
            s.site_editing = name.clone();
            s.status = said.clone();
            s.revision += 1;
        });
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(clippy::let_unit_value, clippy::unit_arg))] // `ThemeWrite` is `()` off wasm
    pub fn delete_site(&self, peers: &Peers) {
        let state = self.read_state(peers);
        let Some(name) = self.loaded_site(peers, &state.site_editing).map(|s| s.name) else { return };
        let write = user_site_themes::delete(peers, &name);
        let said = crate::i18n::t("theme.status_deleted", &[("name", &name)]);
        self.follow(said.clone(), write);
        self.state().update(peers, move |s| {
            s.site_editing = String::new();
            s.status = said.clone();
            s.revision += 1;
        });
    }

    /// `value` = `base\x1fname`. Duplicates the base theme's palette under
    /// the new name and loads it.
    pub fn create_theme(&self, value: &str, peers: &Peers) {
        let (base, name) = value.split_once(FIELD_SEP).unwrap_or((value, ""));
        let name = name.trim().to_ascii_lowercase().replace(' ', "-");
        let Some(base_theme) = theme_tokens::registered(base) else {
            // Keep whatever is loaded — a failed create shouldn't eject
            // the theme being edited (matches the other error branches).
            let editing = self.read_state(peers).editing;
            self.transition(peers, editing, crate::i18n::t("theme.status_unknown_base", &[("base", base)]));
            return;
        };
        let spec = UserThemeSpec {
            name: name.clone(),
            label: default_label(&name),
            scheme: base_theme.scheme.to_string(),
            vars: base_theme.vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        };
        match user_themes::save_theme(peers, spec) {
            Ok(write) => {
                let said = crate::i18n::t("theme.status_created", &[("name", &name)]);
                self.transition(peers, name.clone(), said.clone());
                self.follow(said, write);
            }
            Err(reason) => {
                let editing = self.read_state(peers).editing;
                self.transition(peers, editing, reason);
            }
        }
    }

    /// `value` = `label\x1fscheme\x1ftoken=v\x1ftoken=v…` (the loaded theme's
    /// name comes from state, not the DOM).
    pub fn save_theme(&self, value: &str, peers: &Peers) {
        let mut state = self.read_state(peers);
        state.editing = shown_theme(&state.editing);
        if state.editing.is_empty() {
            return;
        }
        let mut parts = value.split(FIELD_SEP);
        let label = parts.next().unwrap_or("").trim().to_string();
        let scheme = parts.next().unwrap_or("dark").to_string();
        let vars: Vec<(String, String)> = parts
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        let spec = UserThemeSpec {
            name: state.editing.clone(),
            label: if label.is_empty() { default_label(&state.editing) } else { label },
            scheme,
            vars,
        };
        match user_themes::save_theme(peers, spec) {
            Ok(write) => {
                let said = crate::i18n::t("theme.status_saved", &[("name", &state.editing)]);
                self.transition(peers, state.editing.clone(), said.clone());
                self.follow(said, write);
            }
            Err(reason) => self.transition(peers, state.editing.clone(), reason),
        }
    }

    /// Discard the draft: re-install the real current theme (undoes any live
    /// preview) and bump the revision (drops the DOM drafts).
    pub fn revert(&self, peers: &Peers) {
        theme_tokens::reinstall_current();
        let editing = self.read_state(peers).editing;
        self.transition(peers, editing, crate::i18n::t("theme.status_reverted", &[]));
    }

    pub fn delete_theme(&self, peers: &Peers) {
        let mut state = self.read_state(peers);
        state.editing = shown_theme(&state.editing);
        if state.editing.is_empty() {
            return;
        }
        match user_themes::delete_theme(peers, &state.editing) {
            Ok(write) => {
                theme_tokens::reinstall_current();
                let next =
                    theme_tokens::user_theme_names().first().map(|n| n.to_string()).unwrap_or_default();
                let said = crate::i18n::t("theme.status_deleted", &[("name", &state.editing)]);
                self.transition(peers, next, said.clone());
                self.follow(said, write);
            }
            Err(reason) => self.transition(peers, state.editing.clone(), reason),
        }
    }

    // -- Pure read API --

    /// The gallery: every theme, grouped, and the one it shows as the app and as a site.
    fn gallery(&self, peers: &Peers, look: &str) -> Gallery {
        let current = crate::shell::views::settings::model::read_state_for(peers, &self.peer_id).theme;
        let shown = theme_tokens::registered(look).or_else(|| theme_tokens::registered(&current)).unwrap_or(&theme_tokens::DARK);
        let user: Vec<&str> = theme_tokens::user_theme_names();
        let card = |t: &theme_tokens::Theme| GalleryCard {
            name: t.name.to_string(),
            label: theme_tokens::display_label(t),
            swatches: preview::swatches(t),
            selected: t.name == shown.name,
        };
        let (mut builtin, mut styles, mut yours) = (Vec::new(), Vec::new(), Vec::new());
        for t in theme_tokens::all_themes() {
            if user.contains(&t.name) {
                yours.push(card(t));
            } else if t.name.starts_with("style-") {
                styles.push(card(t));
            } else {
                builtin.push(card(t));
            }
        }
        let (site, sheet) = preview::site_theme_for(shown.name);
        Gallery {
            builtin,
            styles,
            yours,
            name: shown.name.to_string(),
            label: theme_tokens::display_label(shown),
            desktop_style: preview::desktop_vars_style(shown),
            site_document: preview::site_document(&site, sheet.as_deref()),
            has_sheet: sheet.is_some(),
        }
    }

    /// The *Site themes* pane.
    fn site_pane(&self, peers: &Peers, editing: &str) -> SitePane {
        let kept = user_site_themes::list(peers);
        // The one named, else the first: the dropdown shows the first, so the editor does too.
        let editing = kept.iter().find(|k| k.name == editing).or(kept.first()).map(|spec| {
            let (theme, sheet) = user_site_themes::to_theme(spec);
            SiteEditing {
                name: spec.name.clone(),
                title: spec.title.clone(),
                based_on_label: theme_tokens::registered(&spec.based_on).map(theme_tokens::display_label).unwrap_or_else(|| spec.based_on.clone()),
                has_sheet: sheet.is_some(),
                values: spec.values.clone(),
                document: preview::site_document(&theme, sheet.as_deref()),
                text: user_site_themes::to_diag(spec),
                sheet: user_site_themes::sheet_text(spec),
                spec: spec.clone(),
                kept_at: {
                    let pid = peers.system_peer_id().to_string();
                    crate::app_paths::user_site_theme_path(crate::app_paths::APP_ID, &pid, &spec.name)
                },
            }
        });
        SitePane {
            kept: kept
                .iter()
                .map(|k| ThemeChoice { name: k.name.clone(), label: k.title.clone(), selected: Some(&k.name) == editing.as_ref().map(|e| &e.name) })
                .collect(),
            bases: kept
                .iter()
                .map(|k| ThemeChoice { name: format!("{OWN_SITE_PREFIX}{}", k.name), label: k.title.clone(), selected: false })
                .chain(ordered_bases().into_iter().map(|t| ThemeChoice {
                    name: t.name.to_string(),
                    label: theme_tokens::display_label(t),
                    selected: t.name == "style-rubric",
                }))
                .collect(),
            editing,
        }
    }

    /// Is `name` referenced by the current settings (chrome theme or site
    /// strict override)? Read from the tree so it works on both arms.
    fn in_use(&self, peers: &Peers, name: &str) -> bool {
        let path = crate::app_paths::settings_path(
            crate::app_paths::APP_ID,
            &self.peer_id,
            crate::shell::views::settings::model::SETTINGS_PATH,
        );
        peers
            .get_entity(&self.peer_id, &path)
            .map(|e| {
                let s = crate::shell::views::settings::model::SettingsState::from_entity(&e);
                s.theme == name || s.site_appearance == name
            })
            .unwrap_or(false)
    }

    pub fn render_output(&self, peers: &Peers) -> ThemeEditorOutput {
        let state = self.read_state(peers);

        let user_names = theme_tokens::user_theme_names();
        // A persisted selection can outrun the registry (boot sync pending,
        // theme deleted elsewhere) — render the empty/list state, don't panic.
        // The one named, else the first of theirs: the dropdown shows the first, so the editor does too (operator
        // 12-20: nothing showed until the dropdown was changed).
        let editing_theme = theme_tokens::registered(&shown_theme(&state.editing));

        let user_themes = user_names
            .iter()
            .map(|n| {
                let t = theme_tokens::lookup(n);
                ThemeChoice {
                    name: n.to_string(),
                    label: t.label.to_string(),
                    selected: Some(*n) == editing_theme.map(|t| t.name),
                }
            })
            .collect();

        let base_themes = ordered_bases()
            .into_iter()
            .map(|t| ThemeChoice {
                name: t.name.to_string(),
                label: theme_tokens::display_label(t),
                selected: t.name == "dark",
            })
            .collect();

        let editing = editing_theme.map(|t| {
            let mut groups: Vec<TokenGroup> = Vec::new();
            for (token, value) in t.vars {
                let title = section_for(token);
                match groups.last_mut() {
                    Some(g) if g.title == title => g.rows.push((token.to_string(), value.to_string())),
                    _ => groups
                        .push(TokenGroup { title, rows: vec![(token.to_string(), value.to_string())] }),
                }
            }
            EditingTheme {
                name: t.name.to_string(),
                label: t.label.to_string(),
                scheme: t.scheme.to_string(),
                in_use: self.in_use(peers, t.name),
                groups,
                kept_at: {
                    let pid = peers.system_peer_id().to_string();
                    crate::app_paths::user_theme_path(crate::app_paths::APP_ID, &pid, t.name)
                },
            }
        });

        let tab = match state.tab.as_str() {
            TAB_DESKTOP => TAB_DESKTOP,
            TAB_SITE => TAB_SITE,
            _ => TAB_GALLERY,
        };
        let gallery = self.gallery(peers, &state.look);
        let site = self.site_pane(peers, &state.site_editing);
        ThemeEditorOutput {
            tab,
            gallery,
            site,
            window_id: self.window_id,
            status: match &*self.saved.borrow() {
                Some((about, t)) if *about == state.status => t.now().copy(state.status.clone()).0,
                _ => state.status,
            },
            revision: state.revision,
            user_themes,
            base_themes,
            editing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn flush() {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }

    /// What the site pane's Save sends: the title, the sheet as shown (untouched), the values.
    fn site_save(model: &ThemeEditorModel, pm: &Peers, title: &str, values: &str) -> String {
        let sheet = model.render_output(pm).site.editing.map(|e| e.sheet).unwrap_or_default();
        format!("{title}\x1f{sheet}\x1f{values}")
    }

    fn packed_save(label: &str, scheme: &str, edits: &[(&str, &str)]) -> String {
        let mut parts = vec![label.to_string(), scheme.to_string()];
        parts.extend(edits.iter().map(|(k, v)| format!("{k}={v}")));
        parts.join("\x1f")
    }

    #[test]
    fn state_round_trips() {
        let s = ThemeEditorState {
            editing: "ocean".into(),
            status: "Saved".into(),
            revision: 7,
            tab: TAB_SITE.into(),
            look: "style-rubric".into(),
            site_editing: "mine".into(),
        };
        assert_eq!(ThemeEditorState::from_entity(&s.to_entity()), s);
    }

    #[tokio::test]
    async fn create_save_delete_lifecycle() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid.clone());

        // Create from dark.
        model.create_theme("dark\x1fDeep Sea", &pm);
        flush().await;
        assert!(theme_tokens::registered("deep-sea").is_some(), "created + registered");
        let out = model.render_output(&pm);
        let editing = out.editing.expect("loaded in editor");
        assert_eq!(editing.name, "deep-sea");
        assert_eq!(editing.label, "Deep sea");
        assert!(!editing.groups.is_empty());
        assert!(out.status.contains("Created"));

        // Save an edited value. (Non-hex CSS colors on purpose — raw hex in
        // this file would ding the ui-lint hex ratchet; any CSS value is
        // legal in a token.)
        let value =
            packed_save("Deep Sea", "dark", &[("--bg", "rgb(0,0,0)"), ("--text", "white")]);
        model.save_theme(&value, &pm);
        flush().await;
        let t = theme_tokens::registered("deep-sea").unwrap();
        assert_eq!(t.label, "Deep Sea");
        assert!(theme_tokens::root_block(t).contains("--bg:rgb(0,0,0);"));
        // Persisted, not just registered.
        let path = crate::app_paths::user_theme_path(crate::app_paths::APP_ID, &pid, "deep-sea");
        let spec = user_themes::spec_from_entity(&pm.get_entity(&pid, &path).unwrap()).unwrap();
        assert_eq!(spec.vars, vec![
            ("--bg".to_string(), "rgb(0,0,0)".to_string()),
            ("--text".to_string(), "white".to_string())
        ]);

        // Delete.
        model.delete_theme(&pm);
        flush().await;
        assert!(theme_tokens::registered("deep-sea").is_none());
        assert!(pm.get_entity(&pid, &path).is_none());
        assert!(model.render_output(&pm).editing.is_none());
    }

    #[tokio::test]
    async fn create_rejects_reserved_name_with_visible_status() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid);
        model.create_theme("dark\x1fsystem", &pm);
        flush().await;
        let out = model.render_output(&pm);
        assert!(out.status.contains("reserved"), "status: {}", out.status);
        assert!(out.editing.is_none());

        // Empty name: the Create click routes through the same validation
        // (no silent DOM-side no-op — D13), and a failed create never
        // ejects a loaded theme.
        model.create_theme("dark\x1fkeepme", &pm);
        flush().await;
        model.create_theme("dark\x1f", &pm);
        flush().await;
        let out = model.render_output(&pm);
        assert!(out.status.contains("empty"), "status: {}", out.status);
        assert_eq!(out.editing.map(|e| e.name), Some("keepme".into()), "loaded theme kept");
        model.delete_theme(&pm);
        flush().await;
    }

    #[tokio::test]
    async fn delete_in_use_theme_reports_reason_and_flags_in_use() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid.clone());
        model.create_theme("light\x1fpaper", &pm);
        flush().await;

        let settings = crate::shell::views::settings::model::SettingsModel::new(2, pid.clone());
        settings.ensure_state(&pm);
        settings.set_theme("paper", &pm);
        flush().await;

        assert!(model.render_output(&pm).editing.unwrap().in_use, "in_use flagged");
        model.delete_theme(&pm);
        flush().await;
        let out = model.render_output(&pm);
        assert!(out.status.contains("current theme"), "status: {}", out.status);
        assert!(theme_tokens::registered("paper").is_some(), "refused — still present");

        settings.set_theme("dark", &pm);
        flush().await;
        model.delete_theme(&pm);
        flush().await;
        assert!(theme_tokens::registered("paper").is_none());
    }

    /// ⭐ The gallery lists every theme in its group and shows one as the app and as a site; *Edit a copy as a site
    /// theme* keeps a site theme from a style and opens it in the site pane, with the style's sheet and an export.
    #[tokio::test]
    async fn the_gallery_shows_a_theme_and_a_copy_becomes_a_site_theme() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid);
        let out = model.render_output(&pm);
        assert_eq!(out.tab, TAB_GALLERY, "the gallery is the first pane");
        assert_eq!(out.gallery.styles.len(), crate::base::theme_styles::STYLE_THEMES.len());
        assert!(out.gallery.builtin.iter().any(|c| c.name == "dark"));
        assert!(out.gallery.builtin.iter().all(|c| c.swatches.len() == 4), "a card without its four colours");

        model.look_at("style-rubric", &pm);
        flush().await;
        let out = model.render_output(&pm);
        assert_eq!(out.gallery.name, "style-rubric");
        assert!(out.gallery.has_sheet, "a style is shown with its own sheet");
        assert!(out.gallery.site_document.contains("A sample page"));
        assert!(out.gallery.desktop_style.contains("--bg:"));

        model.copy_as_site("style-rubric", &pm);
        flush().await;
        let out = model.render_output(&pm);
        assert_eq!(out.tab, TAB_SITE);
        let e = out.site.editing.expect("the copy is open");
        assert_eq!(e.name, "rubric-copy");
        assert!(e.has_sheet && e.text.contains("\"sheets\"") && e.sheet.contains("@import"), "{}", e.text);
        assert!(e.values.iter().any(|(k, v)| k == "accent" && !v.is_empty()));

        // A second copy takes the next free name; saving a value is kept; delete empties the pane.
        model.copy_as_site("style-rubric", &pm);
        flush().await;
        assert_eq!(model.render_output(&pm).site.editing.unwrap().name, "rubric-copy-2");
        model.save_site(&site_save(&model, &pm, "Mine", "accent=rgb(1,2,3)"), &pm);
        flush().await;
        let e = model.render_output(&pm).site.editing.unwrap();
        assert_eq!((e.title.as_str(), e.values.clone()), ("Mine", vec![("accent".to_string(), "rgb(1,2,3)".to_string())]));
        model.delete_site(&pm);
        flush().await;
        let out = model.render_output(&pm);
        assert_eq!(out.site.kept.len(), 1);
        assert_eq!(out.site.editing.map(|e| e.name), Some("rubric-copy".to_string()), "the pane opens on the one left");
    }

    /// ⭐ With themes kept and none named, each pane opens on the first — the one its dropdown shows — and Save acts
    /// on it (operator 12-20: *it doesn't show the thing until you trigger the drop-down change*).
    #[tokio::test]
    async fn a_pane_opens_on_the_first_theme_its_dropdown_shows() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let maker = ThemeEditorModel::new(1, pid.clone());
        maker.copy_as_site("style-rubric", &pm);
        maker.create_theme("dark\x1ffirst-one", &pm);
        flush().await;
        let fresh = ThemeEditorModel::new(2, pid);
        let out = fresh.render_output(&pm);
        let site = out.site.editing.expect("the site pane shows the first kept");
        assert_eq!(Some(site.name.as_str()), out.site.kept.first().map(|k| k.name.as_str()));
        assert!(out.site.kept.first().is_some_and(|k| k.selected), "and the dropdown says the same");
        assert_eq!(out.editing.map(|e| e.name), Some("first-one".to_string()), "so does the app pane");
        fresh.save_site(&site_save(&fresh, &pm, "Renamed", "accent=rgb(9,9,9)"), &pm);
        flush().await;
        assert_eq!(fresh.render_output(&pm).site.editing.unwrap().title, "Renamed", "Save acts on the one shown");
        maker.delete_theme(&pm);
        flush().await;
    }

    /// *Save the text* keeps the record the text says, and a mistake keeps nothing and says where it is.
    #[tokio::test]
    async fn the_text_form_saves_the_record_and_a_mistake_says_where() {
        let pm = Peers::new_direct();
        let model = ThemeEditorModel::new(1, pm.system_peer_id().to_string());
        model.copy_as_site("style-rubric", &pm);
        flush().await;
        let text = model.render_output(&pm).site.editing.unwrap().text;
        model.save_site_text(&text.replacen("\"title\": \"Rubric copy\"", "\"title\": \"From text\"", 1), &pm);
        flush().await;
        assert_eq!(model.render_output(&pm).site.editing.unwrap().title, "From text", "{text}");
        model.save_site_text("{\"title\": \"x\",, }", &pm);
        flush().await;
        let out = model.render_output(&pm);
        assert!(out.status.contains("Line") && out.status.contains("15") && out.status.contains("a value"), "{}", out.status);
        assert_eq!(out.site.editing.unwrap().title, "From text", "nothing kept");
    }

    /// A site theme the person made is the first choice of *New theme from*, and a theme started from it carries its
    /// values and what it was started from (so a style's sheet), not a default (operator 12-20: it could not be done).
    #[tokio::test]
    async fn a_site_theme_you_made_is_the_start_of_another() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid);
        model.copy_as_site("style-rubric", &pm);
        flush().await;
        model.save_site(&site_save(&model, &pm, "Mine", "accent=rgb(1,2,3)"), &pm);
        flush().await;

        let out = model.render_output(&pm);
        let first = out.site.bases.first().expect("bases");
        assert_eq!((first.name.as_str(), first.label.as_str()), ("site:rubric-copy", "Mine"), "yours come first");
        assert!(out.site.bases.iter().any(|b| b.name == "style-rubric" && b.selected), "the default start is unchanged");

        model.create_site("site:rubric-copy\x1ffork", &pm);
        flush().await;
        let e = model.render_output(&pm).site.editing.expect("the fork is open");
        assert_eq!(e.name, "fork");
        assert_eq!(e.spec.based_on, "style-rubric", "started from what the source was started from");
        assert!(e.has_sheet, "so the style's sheet comes with it");
        assert_eq!(e.values, vec![("accent".to_string(), "rgb(1,2,3)".to_string())], "the source's values, as typed");
        assert!(e.kept_at.ends_with("/app/entity-browser/site-themes/fork") && e.kept_at.starts_with('/'), "{}", e.kept_at);
    }

    /// A desktop theme the person made is a choice of *New theme from* (operator 12-20 asked; it already was).
    #[tokio::test]
    async fn a_desktop_theme_you_made_is_the_start_of_another() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid);
        model.create_theme("dark\x1fmine-one", &pm);
        flush().await;
        let out = model.render_output(&pm);
        assert_eq!(out.base_themes.first().map(|t| t.name.as_str()), Some("mine-one"), "yours come first");
        model.create_theme("mine-one\x1fmine-two", &pm);
        flush().await;
        let e = model.render_output(&pm).editing.expect("mine-two is open");
        assert_eq!(e.name, "mine-two");
        assert!(e.kept_at.ends_with("/app/entity-browser/themes/mine-two") && e.kept_at.starts_with('/'), "{}", e.kept_at);
        model.delete_theme(&pm);
        flush().await;
    }

    #[tokio::test]
    async fn revision_bumps_on_each_transition() {
        let pm = Peers::new_direct();
        let pid = pm.system_peer_id().to_string();
        let model = ThemeEditorModel::new(1, pid);
        model.create_theme("dark\x1fone", &pm);
        flush().await;
        let r1 = model.render_output(&pm).revision;
        model.revert(&pm);
        flush().await;
        let r2 = model.render_output(&pm).revision;
        assert!(r2 > r1, "revert bumps revision ({r1} → {r2})");
        model.delete_theme(&pm);
        flush().await;
    }
}
