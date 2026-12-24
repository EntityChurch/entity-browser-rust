//! Host side of the Games window — a launcher grid plus a **sandboxed iframe**
//! running a self-contained entity-app bundle, with the entity-apps postMessage
//! protocol and save-state persisted to the tree.
//!
//! A third-party JS app bundle runs `sandbox="allow-scripts allow-downloads …"`
//! (the full set: `domain::apps::app_sandbox`) and **not**
//! `allow-same-origin`: an opaque origin that can run JS but can't reach our DOM,
//! storage, or origin — `postMessage` is the only channel. An **L5 app** (an
//! `AppDelivery::Src` payload — our own trusted stripped browser-rust) additionally
//! gets `allow-same-origin` so it can load its own wasm; see [`render_player`] for
//! the trust-tiered rationale. Upstream contract: `entity-apps/docs/EMBEDDING.md`.
//!
//! Protocol (app `source:'entity-app'` ↔ host `source:'entity-host'`):
//! - app `ready-for-init` → host `init {state, locale, dir}` (saved object or
//!   null; plus the host locale id + `ltr`/`rtl` so the app localizes itself —
//!   the sandbox is a separate document our `<html lang/dir>` can't reach, i18n P2)
//! - app `state {state}`  → host persists it, keyed by game id
//!
//! The iframe is created **inside the window's shadow DOM**, so the `message`
//! listener captures the frame element directly (a shadow-DOM iframe is not
//! reachable via `document.getElementById`). The returned [`Closure`] is owned
//! by the window for the frame's lifetime; the window removes the listener on
//! drop / rebuild (see `views::games`).

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, MessageEvent};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::domain::apps::format::{AppSave, AppSize};
use crate::domain::apps::paths::GAMES_SET;
use crate::domain::apps::save_retention::{SaveRing, DEFAULT_RETAIN};
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::adapters::entity::peers::Peers;

use crate::shell::views::games::{FILTER_EVENT, SELECT_EVENT};

/// Trailing-edge debounce for save-state writes. A running app posts a `state`
/// message on every move; coalescing them to ~one write per quiet interval
/// keeps the content-store write/reclaim rate stable and predictable (the
/// design's lever #2) without losing the latest save — teardown flushes any
/// pending write (back-to-grid / rebuild / window close).
const SAVE_DEBOUNCE_MS: i32 = 1000;

/// Bump `window.__entity_app_save_seq` — a monotone count of save-state writes
/// performed by any app host in this page. See the comment at `flush` in
/// [`render_player`] for why this is page-level rather than an iframe stamp.
/// Best-effort diagnostics: every failure path leaves the counter alone.
fn note_save_written() {
    let Some(win) = web_sys::window() else { return };
    let key = JsValue::from_str("__entity_app_save_seq");
    let prev = js_sys::Reflect::get(&win, &key)
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let _ = js_sys::Reflect::set(&win, &key, &JsValue::from_f64(prev + 1.0));
}

/// Player layout CSS, injected as a `<style>` by [`render_player`]. Replicates
/// the entity-apps reference host (`templates/index.html`): the iframe is NOT
/// stretched to fill the whole window — it's a stage **capped + centered** in a
/// scrollable area, going **full-bleed only on a narrow viewport**. The game's
/// canvas fills whatever box we give it (SDK `.entity-canvas` is
/// `flex:1;min-height:0`, board 'fit' mode), so the box dimensions ARE the look
/// — fill-100% made it squashed in a short tiled window and stretched huge when
/// maximized. Class names `gm-*` to avoid collisions.
///
/// The per-axis caps come from **custom properties** the host sets inline on the
/// stage (`stage_style`), so one stylesheet serves every app: the per-set
/// default (`--gm-max-*` = 680px for games, `none` for tools) AND a per-app
/// `size` hint (a number caps + centers that axis; `none` fills it). Custom
/// props rather than inline `max-width` so the mobile `@media` override still
/// wins (an inline declaration would outrank the stylesheet). When an axis is a
/// definite size (`--gm-h`), `--gm-align:flex-start` keeps the top reachable so
/// a too-tall app **scrolls** instead of clipping its head off-screen.
///
/// Two more states ride on top, both driven by `views::games::stage`:
/// `.gm-expanded` on the area (the stage fills the window) and `.gm-fs` on the
/// player (we are on the physical screen, so Expand is withdrawn — it could
/// only be "on").
///
/// **There is deliberately no `:fullscreen` rule here, and this note is why.**
/// The obvious one — `.gm-player:fullscreen{width:100%;height:100%;background:…}`
/// — is dead code: measured in Firefox 149, a fullscreen element already
/// computes `position:fixed` at the full viewport with the wrapper's own inline
/// background intact, and the UA sizing is `!important`, so an author rule could
/// not change it even if it wanted to. If you add one anyway, note that
/// `:fullscreen` and `:-webkit-full-screen` must be **separate rules**:
/// `CSS.supports('selector(:-webkit-full-screen)')` is **false** in Firefox, and
/// one unknown selector drops the whole list — measured, a list of the two
/// parsed to **zero** rules while the standalone `:fullscreen` rule survived.
const GAMES_PLAYER_CSS: &str = "\
.gm-stage-area{flex:1;min-height:560px;display:flex;justify-content:center;\
align-items:stretch;padding:0;overflow:auto;background:var(--bg, #101018);}\
.gm-stage{display:flex;flex-direction:column;width:100%;\
max-width:var(--gm-max-w,680px);max-height:var(--gm-max-h,680px);\
height:var(--gm-h,auto);align-self:var(--gm-align,stretch);\
overflow:hidden;border:1px solid var(--border, #2a2a3e);\
border-radius:10px;background:var(--surface, #15151a);}\
.gm-frame{flex:1;width:100%;min-height:0;display:block;border:0;\
background:var(--surface, #15151a);}\
.gm-bar-actions{margin-inline-start:auto;flex-shrink:0;display:flex;gap:8px;}\
.gm-back{white-space:nowrap;flex-shrink:0;}\
.gm-name{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}\
.gm-bar-btn{cursor:pointer;\
background:var(--surface-hover, #22223a);color:var(--text, #e2e2ea);\
border:1px solid var(--border, #2a2a3e);border-radius:6px;padding:5px 12px;\
font-size:13px;font-family:inherit;white-space:nowrap;}\
.gm-bar-btn[hidden]{display:none;}\
.gm-file-status{min-width:0;overflow:hidden;text-overflow:ellipsis;\
white-space:nowrap;font-size:12px;color:var(--text-muted, #9a9ab0);}\
.gm-file-btn.gm-file-requested{border-color:var(--accent, #6c8cff);\
box-shadow:0 0 0 2px var(--accent, #6c8cff);}\
.gm-stage-area.gm-expanded{padding:0;}\
.gm-stage-area.gm-expanded>.gm-stage{max-width:none;max-height:none;\
height:auto;align-self:stretch;border:0;border-radius:0;}\
.gm-player.gm-fs .gm-expand-btn{display:none;}\
@media (max-width:640px){\
.gm-stage-area{padding:0;min-height:70vh;}\
.gm-stage{max-width:none;max-height:none;height:auto;align-self:stretch;\
border:0;border-radius:0;}\
.gm-expand-btn{display:none;}\
.gm-bar{flex-wrap:wrap;row-gap:6px;gap:8px !important;padding:6px 8px !important;}\
.gm-bar-actions{flex-wrap:wrap;gap:6px;}\
.gm-bar-btn{padding:5px 9px;}\
.gm-file-status{order:10;flex-basis:100%;}\
}\
:host(.kb-open) .window:focus-within .gm-stage-area{min-height:0 !important;\
max-height:calc(var(--vvh, 100vh) - 56px);}\
:host(.kb-open) .window:focus-within .gm-stage{height:auto;\
max-height:calc(var(--vvh, 100vh) - 56px);}";

/// Inline `style` for the stage element — the per-axis size resolution. Sets the
/// `--gm-*` custom props [`GAMES_PLAYER_CSS`] reads. Resolution:
/// - `size` absent → per-set default: a **game** keeps the 680×680 square cap;
///   any other set **fills** both axes (`none`).
/// - `size` present → per axis: `Some(n)` caps to `n`px (and, for height, pins a
///   definite height so a too-tall app scrolls); `None` fills that axis.
fn stage_style(size: Option<AppSize>, is_game: bool) -> String {
    // The per-set default both axes fall back to when `size` omits them.
    let default_cap = if is_game { Some(680u32) } else { None };
    let (w, h) = match size {
        Some(s) => (s.width, s.height),
        None => (default_cap, default_cap),
    };
    let mut style = String::new();
    match w {
        Some(n) => style.push_str(&format!("--gm-max-w:{n}px;")),
        None => style.push_str("--gm-max-w:none;"),
    }
    match h {
        Some(n) => {
            // Definite height → cap + pin + top-anchor (scroll past, don't clip).
            style.push_str(&format!("--gm-max-h:{n}px;--gm-h:{n}px;--gm-align:flex-start;"));
        }
        None => style.push_str("--gm-max-h:none;"),
    }
    style
}

/// One card's worth of an app — **display copies only.**
///
/// ⭐ Not an [`AppEntry`](crate::domain::apps::format::AppEntry), and that is the cutover
/// in one type. §2.4's catalog
/// entry carries `name`/`glyph`/`category`/`description` *"so a launcher renders
/// without fetching every release"* and **nothing that decides what runs** (R3);
/// the deployed entry carries both on the same struct. A grid keyed to
/// `AppEntry` would therefore either have to be written twice, or hand this
/// renderer a half-defaulted entry whose `reach` and `requires` mean nothing —
/// the kind of value somebody later reads in good faith.
///
/// `crate::domain::apps::launcher::LauncherApp` is what both arms produce; this is the
/// slice of it a card draws.
pub struct GridCard {
    /// The set, for the chip filter and for the selection the click emits.
    pub set: &'static str,
    pub id: String,
    /// ⭐ **Whose app this is** — the third segment of the selection a click
    /// emits (`{set}/{id}@{publisher}`). Not display copy: without it two
    /// publishers' same-`id` apps emit the same value and clicking either opens
    /// whichever sorted first (R1, `B-76`).
    pub publisher: String,
    pub name: String,
    pub description: String,
    pub glyph: Option<String>,
    /// Inline-SVG body, sanitized by [`sanitize_svg`]. `None` on the §2 arm —
    /// §2.4 carries no icon and only the release does, so the badge falls back
    /// to the glyph and then the first letter.
    pub icon: Option<String>,
    pub category: Option<String>,
    /// The app's `tags` (`B-146`): the category facet, the maturity marker and
    /// what the search box reads. Empty when the publisher wrote none.
    pub tags: Vec<String>,
    /// ⭐ Where the app stands for this person (`B-257` U4) — drawn off the
    /// person's own list only, where every card would otherwise say the same.
    pub mark: Option<CardMark>,
    /// ⭐ Installed, downloading, partly held (`B-257` I4) — only for an app
    /// the person installed, and only once a count has landed.
    pub install: Option<crate::domain::apps::install::State>,
}

/// The mark an install state draws on a card and in the List — `None` for a
/// state that is not about an installed app.
fn install_mark(state: crate::domain::apps::install::State) -> Option<Element> {
    use crate::domain::apps::install::State;
    let label = match state {
        State::Installed => crate::i18n::t("apps.mark_installed", &[]),
        State::Downloading { percent } => crate::i18n::t("apps.mark_downloading", &[("percent", &percent.to_string())]),
        State::Incomplete { percent } => crate::i18n::t("apps.mark_incomplete", &[("percent", &percent.to_string())]),
        State::NotInstalled | State::NetworkApp => return None,
    };
    Some(crate::shell::dom::components::state_mark(&label, state.word()))
}

/// ⭐ **A card's state mark** (`B-257` U4, design (b) §3). Derived by the window
/// from the person's own list, never a second record (`AP82`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardMark {
    /// On the person's own list: a publisher the site carries or they added,
    /// or an app they opened.
    InMyApps,
    /// Found here and not on their list; opening it adds this one app.
    Available,
}

impl CardMark {
    /// The i18n key of the mark's label.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::InMyApps => "apps.mark_in_my_apps",
            Self::Available => "apps.mark_available",
        }
    }
    /// The `data-mark` word a gate reads.
    pub fn word(self) -> &'static str {
        match self {
            Self::InMyApps => "in-my-apps",
            Self::Available => "available",
        }
    }
}

/// ⭐ **How the list draws** (`B-257` U5, design (b) §3–§4): the minimal card,
/// or the table — the S9 table, which stacks into labelled cards in a narrow
/// window, so the List *is* the detailed card on a phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Icons,
    List,
}

impl GridCard {
    /// The category value the chip filter folds — a `category:` tag first,
    /// then the field ([`crate::domain::apps::facets::category_of`]).
    pub fn chip_category(&self) -> Option<&str> {
        crate::domain::apps::facets::category_of(&self.tags, self.category.as_deref())
    }

    /// What the chip row reads off this app (`B-257`: its tags too).
    pub fn chip_entry(&self) -> crate::domain::apps::category::Entry<'_> {
        crate::domain::apps::category::Entry { set: self.set, category: self.chip_category(), tags: &self.tags }
    }
}

/// ⭐ **The search box over the grid** (`B-146` §6) — what it holds. Its
/// focus survives the keystroke's rebuild through `util::capture_focus`, as
/// every draft-tracked field's does.
#[derive(Debug, Clone, Copy)]
pub struct SearchBox<'a> {
    pub query: &'a str,
}

/// ⭐ **The toggle that lists `maturity:debug` apps** (`B-146` §5) — drawn only
/// when the population holds some, so it never claims to control nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebugToggle {
    pub shown: bool,
    /// How many debug apps the toggle would add (or is showing).
    pub count: usize,
}

/// Everything the launcher grid draws.
///
/// A struct rather than eight positional arguments: two callers with different
/// answers for `chrome` and `chips` is exactly where a positional list
/// starts getting mis-ordered silently.
pub struct GridView<'a> {
    /// Every set's apps, each carrying its own set. Clicking a card emits a
    /// `select_game` window event carrying `"{set}/{id}"` — an id alone is
    /// ambiguous once both sets share a window.
    pub entries: &'a [GridCard],
    /// The chip row to render. Empty means "nothing worth filtering" and no
    /// chips are drawn (see `apps::category::chips_for`).
    pub chips: &'a [crate::domain::apps::category::Chip],
    /// The selected chip key; the grid shows the entries that pass it
    /// ([`crate::domain::apps::category::passes`]).
    pub filter: &'a str,
    /// ⭐ **Everything this grid offers around its cards, as ONE value** —
    /// [`crate::shell::views::games::stage::launcher_chrome`], derived from which
    /// launcher this is. It was three parallel booleans for about an hour, and
    /// the browser caught two of them wired to each other's meaning.
    pub chrome: crate::shell::views::games::stage::LauncherChrome,
    /// Heads the grid.
    pub title: &'a str,
    /// Shown when there are no entries at all, so the window degrades to
    /// "nothing here yet" rather than a blank panel.
    pub empty_msg: &'a str,
    /// ⭐ **The caption of the way back to the person's own list.** ⚠ A
    /// caption, never the decision — `chrome.back_to_own` is the only thing
    /// that decides whether the control is drawn. It was an `Option` doing
    /// both jobs, and splitting the pair is the same lesson as `chrome`
    /// itself: one fact, one place.
    pub back_label: &'a str,
    /// ⭐ **Who published each card**, keyed by publisher peer-id —
    /// [`crate::domain::apps::sources::publisher_lines`], which is **empty when the
    /// list has one publisher** because then there is nothing to tell apart.
    /// A card whose publisher is absent from the map draws no line.
    pub publisher_lines:
        &'a std::collections::BTreeMap<String, crate::domain::apps::sources::PublisherLine>,
    /// ⭐ **While browsing a publisher: put them in my list, or take them out**
    /// (`B-133`, §2.6's *source*). `None` when there is nothing to decide —
    /// the person's own list, or a publisher the site already carries.
    pub list_control: Option<ListControl>,
    /// ⭐ **The publisher chip row** (`B-133`'s *by publisher*, a filter in the
    /// one view). Drawn only with two or more; empty while browsing.
    pub publishers: &'a [crate::domain::apps::sources::PublisherChip],
    /// The publisher the grid is narrowed to, already resolved against
    /// `publishers` — `""` = all.
    pub publisher_filter: &'a str,
    /// The search box, or `None` for a grid that offers none (the built-in
    /// programs). ⚠ `entries` arrive ALREADY searched — the box is drawn here,
    /// the filtering is the window's (`apps::facets::matches_search`).
    pub search: Option<SearchBox<'a>>,
    /// The debug-apps toggle; `None` when the population holds none.
    pub debug: Option<DebugToggle>,
    /// A registry is pinned, so *Search the registry* can be offered — where
    /// `chrome.registry` says this launcher offers it at all.
    pub registry_pinned: bool,
    /// In the registry scope: what the walk has read, in place of the browse
    /// note. `None` everywhere else.
    pub walk: Option<crate::shell::views::games::stage::WalkLine>,
    /// ⭐ *Couldn't reach …* — the hosts this session asked for apps and never
    /// heard from (`apps::sources::unreachable_hosts`), so an empty or short
    /// grid says why. `None` when every host answered.
    pub unreachable: Option<&'a str>,
    /// The *Search the registry* tab is the selected one (`B-257` U3).
    pub in_registry: bool,
    /// *Icons* or *List* (`B-257` U5); `None` for a grid that offers no choice
    /// (the built-in programs).
    pub layout: Option<Layout>,
}

/// The browse's one durable verb — see [`GridView::list_control`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListControl {
    pub publisher: String,
    /// `true` → the person added them, so the control removes.
    pub added: bool,
}

/// The launcher grid: a control row over one card per catalog entry.
pub fn render_grid(container: &Element, ctx: &DomCtx, view: &GridView) {
    let GridView {
        entries,
        chips,
        filter,
        chrome,
        title,
        empty_msg,
        back_label,
        publisher_lines,
        list_control: _,
        publishers,
        publisher_filter,
        search,
        debug,
        registry_pinned,
        walk: _,
        unreachable,
        in_registry: _,
        layout,
    } = *view;
    // Resolve the persisted selection against the chips that will actually be
    // drawn: a key whose chip is absent from this catalog shows everything
    // rather than an empty grid nobody can explain
    // ([`crate::domain::apps::category::effective`]). Resolved once, here, so the
    // control row's highlight and the grid's own filtering can never disagree.
    let filter = crate::domain::apps::category::effective(chips, filter);
    util::clear_children(container);

    let wrap = util::create_element("div");
    // The same body the Saves panel uses — see `theme::PANEL_SURFACE` for why
    // the floor is a min-height and not 100%.
    util::set_attr(&wrap, "style", crate::shell::dom::theme::PANEL_SURFACE);
    // What a gate reads to know the GRID is drawn (and not the player, a panel
    // or *Opening…*), now that no filter is a `data-chip` button (`B-257` U3).
    util::set_attr(&wrap, "data-view", "grid");
    // Keyed, and so is every block in it that comes and goes: an unkeyed one
    // that appears takes over the element below it — the search box being
    // typed in, an open select (`B-270`).
    util::set_attr(&wrap, "data-key", "apps-grid");

    // ⭐ **The scope tabs, with the launcher-level panels at the right**
    // (`B-257` U3, design (b) §2): *My apps* · *Search the registry* are two
    // views of one list, so they are tabs, not a button in the filter row.
    // On the person's own list the row carries the heading too, when there are
    // no tabs to say where you are — one row, not a row of buttons over a title.
    let scope = scope_row(ctx, chrome, registry_pinned, view.in_registry, title);
    let title_in_row = scope.as_ref().is_some_and(|(_, t)| *t);
    if let Some((row, _)) = scope {
        util::set_attr(&row, "data-key", "apps-scope");
        util::append(&wrap, &row);
    }

    // ⭐ **The way out of a browse comes FIRST, above the heading.** It is the
    // same shape `render_refusal` uses for its way back, and it is above the
    // title for the reason the title changed at all: the heading says *whose*
    // catalog this is, so the control that leaves it has to be adjacent to the
    // sentence that says you are not home.
    if chrome.back_to_own {
        let row = crate::shell::dom::components::filter_bar();
        util::append(
            &row,
            &crate::shell::dom::components::button_value(
                ctx,
                &format!("\u{2190} {back_label}"),
                crate::shell::dom::components::ButtonKind::Small,
                crate::shell::views::games::SUBJECT_EVENT,
                // The empty subject — this profile's own estate.
                "",
            ),
        );
        if let Some(control) = view.list_control.as_ref() {
            let (key, event, kind) = if control.added {
                ("apps.remove_source", crate::shell::views::games::REMOVE_SOURCE_EVENT, crate::shell::dom::components::ButtonKind::Secondary)
            } else {
                ("apps.add_source", crate::shell::views::games::ADD_SOURCE_EVENT, crate::shell::dom::components::ButtonKind::Primary)
            };
            let b = crate::shell::dom::components::button_value(ctx, &crate::i18n::t(key, &[]), kind, event, &control.publisher);
            util::set_attr(&b, "data-field", "apps-list-control");
            util::set_attr(&b, "data-added", if control.added { "true" } else { "false" });
            util::append(&row, &b);
        }
        util::set_attr(&row, "data-key", "apps-back");
        util::append(&wrap, &row);
        // ⭐⭐ **The sentence the operator asked for twice.** A heading that
        // names a publisher says where you are; it does not say that being here
        // took nothing, and *that* is the half a person cannot see. Reported as
        // *"I have to browse their apps, and then it puts me in a filtered
        // view … how do I get in and out of the view? What does this mean?"* —
        // the way out was a 13px button over a changed title, and nothing
        // anywhere said what the view WAS.
        //
        // ⚠ Drawn off the SAME flag as the way back: *there is a way back* and
        // *you are in somebody else's catalog* are one fact, and two fields for
        // one fact is how a surface ends up with a note and no way out (or
        // worse, the other way round).
        let note = crate::shell::dom::components::hint_line(&crate::i18n::t("apps.browse_note", &[]));
        util::set_attr(&note, "data-key", "apps-browse-note");
        util::append(&wrap, &note);
    }

    // The heading — unless the scope row already said it, or the *My apps*
    // tab does (`B-257` U3): the registry scope keeps its own, which names
    // the registry.
    let tabs_say_it = chrome.registry && registry_pinned && !view.in_registry;
    if !title_in_row && !tabs_say_it {
        let title_el = util::create_element("div");
        util::set_attr(&title_el, "style", crate::shell::dom::theme::PANEL_TITLE);
        util::set_text(&title_el, title);
        util::set_attr(&title_el, "data-key", "apps-title");
        util::append(&wrap, &title_el);
    }

    // ⭐ *Couldn't reach …* under the heading, above every control: it is why
    // the grid below is short or empty, and it names the host, which is the
    // whole diagnosis when the host is `localhost` on a phone (`B-257` 12-02 (d)).
    if let Some(line) = unreachable {
        let el = crate::shell::dom::components::hint_line(line);
        util::set_attr(&el, "data-field", "apps-unreachable");
        util::set_attr(&el, "data-key", "apps-unreachable");
        util::append(&wrap, &el);
    }

    // The control row comes BEFORE the empty check, deliberately. A save
    // outlives its catalog: with no apps published (or an origin gone away) the
    // grid is empty while the saves are still there, and hiding the way into
    // them behind "no apps available" would make the user's own data
    // unreachable from the only surface that manages it.
    // ⭐ The search box first — it is the control a person reaches for when
    // the grid is long, and it narrows what every chip below counts.
    // The registry scope says what the walk has read, and offers the next
    // chunk — the person decides when more is fetched. ⭐ Status, not a
    // warning (`B-257` U2): a hint, never S4's ⚠ tone.
    if let Some(w) = view.walk.as_ref() {
        for line in &w.lines {
            util::append(&wrap, &crate::shell::dom::components::hint_line(line));
        }
        if w.more {
            let row = crate::shell::dom::components::filter_bar();
            let b = crate::shell::dom::components::button_value(
                ctx,
                &crate::i18n::t("apps.walk_more", &[]),
                crate::shell::dom::components::ButtonKind::Small,
                crate::shell::views::games::WALK_MORE_EVENT,
                "1",
            );
            util::set_attr(&b, "data-control", "walk-more");
            util::append(&row, &b);
            util::set_attr(&row, "data-key", "apps-walk-more");
            util::append(&wrap, &row);
        }
    }
    if let Some(s) = search {
        let (row, _input) = search_row(ctx, s.query);
        util::set_attr(&row, "data-key", "apps-search");
        util::append(&wrap, &row);
    }
    if let Some(row) = filter_row(ctx, chips, filter, publishers, publisher_filter, debug, layout) {
        util::set_attr(&row, "data-key", "apps-filter");
        util::append(&wrap, &row);
    }

    if entries.is_empty() {
        let hint = util::create_element("div");
        util::set_attr(&hint, "style", crate::shell::dom::theme::HINT);
        util::set_text(&hint, empty_msg);
        util::append(&wrap, &hint);
        util::append(container, &wrap);
        return;
    }

    // ⭐ *List* (`B-257` U5): the same population, the same filter, as a table.
    if layout == Some(Layout::List) {
        let shown: Vec<&GridCard> =
            entries.iter().filter(|e| crate::domain::apps::category::admits(filter, e.chip_entry())).collect();
        if shown.is_empty() {
            let hint = util::create_element("div");
            util::set_attr(&hint, "style", crate::shell::dom::theme::HINT);
            util::set_text(&hint, empty_msg);
            util::append(&wrap, &hint);
        } else {
            util::append(&wrap, &list_table(ctx, &shown, publisher_lines, chrome));
        }
        util::append(container, &wrap);
        return;
    }

    let grid = util::create_element("div");
    util::set_attr(
        &grid,
        "style",
        // `grid-auto-rows:1fr` stretches every card in a row to the tallest, so a
        // long-description card no longer makes its neighbours look stunted —
        // combined with the clamped description below, cards read as uniform.
        "display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));\
         grid-auto-rows:1fr;gap:14px;",
    );
    let mut drawn = 0usize;
    for e in entries {
        let set = e.set;
        if !crate::domain::apps::category::admits(filter, e.chip_entry()) {
            continue;
        }
        drawn += 1;
        let (fg, bg) = accent_for(&e.id);
        let card = util::create_element_with_class("button", "app-card");
        util::set_attr(
            &card,
            "style",
            &format!(
                "display:flex;flex-direction:column;gap:12px;height:100%;text-align:start;\
                 cursor:pointer;box-sizing:border-box;padding:16px;border-radius:14px;\
                 border:1px solid var(--border, #2a2a3e);\
                 background:var(--surface, #1a1a26);color:var(--text, #e2e2ea);\
                 font-family:inherit;--app-fg:{fg};"
            ),
        );
        // Header row: a large colored icon badge beside the (single-line) name
        // and, under the name, the app's words (`B-257` 12-02 (d): *"the icons
        // need to be bigger"*, and no empty band in the middle of a card).
        let head = util::create_element("div");
        util::set_attr(
            &head,
            "style",
            // The end padding keeps the name clear of the corner *Details* control.
            "display:flex;align-items:flex-start;gap:14px;min-width:0;padding-inline-end:30px;",
        );
        util::append(&head, &icon_badge(e, &fg, &bg, BADGE_CARD));
        let title = util::create_element("div");
        util::set_attr(&title, "style", crate::shell::dom::theme::APP_CARD_TITLE);
        let name_row = util::create_element("div");
        util::set_attr(&name_row, "style", "display:flex;align-items:center;gap:8px;min-width:0;min-height:24px;");

        let name = util::create_element("div");
        util::set_attr(
            &name,
            "style",
            // Two lines, then an ellipsis: a phone's two-column grid leaves a
            // name ~110px, and one line cut most of them to a syllable.
            "font-size:15px;font-weight:600;line-height:1.3;min-width:0;flex:1;\
             overflow:hidden;overflow-wrap:anywhere;display:-webkit-box;\
             -webkit-box-orient:vertical;-webkit-line-clamp:2;",
        );
        util::set_text(&name, &e.name);
        util::append(&name_row, &name);
        util::append(&title, &name_row);

        // Native tooltip carries the full text the 2-line clamp may truncate —
        // a zero-chrome home for the "extended" card info for now.
        if !e.description.is_empty() {
            util::set_attr(&card, "title", &format!("{}\n\n{}", e.name, e.description));
        }

        // ⭐ LABS / DEBUG under the name: it says *not finished*, and it must
        // not take the name's width (`B-146` §5; `data-maturity` is the gate's).
        if let Some(m) = maturity_pill(e) {
            let row = util::create_element("div");
            util::set_attr(&row, "style", crate::shell::dom::theme::APP_LABEL_ROW);
            util::append(&row, &m);
            util::append(&title, &row);
        }
        util::append(&head, &title);
        util::append(&card, &head);

        // ⭐ **The description, back on the card** (`B-257` 12-02 (e)). The
        // operator, after a day with tags here: *"the tags don't really give
        // you that much information"*, and the card had a gap where a short
        // row of words left the foot hanging. Two lines, clamped, and always
        // two lines tall, so every card in a row is one height and the foot
        // sits right under it. The words stay on the List and the details
        // screen, where pressing one filters.
        let desc = util::create_element("div");
        util::set_attr(&desc, "style", crate::shell::dom::theme::APP_CARD_DESC);
        util::set_text(&desc, &e.description);
        util::append(&card, &desc);
        let foot = util::create_element("div");
        util::set_attr(&foot, "style", crate::shell::dom::theme::APP_CARD_FOOT);

        // ⭐ `B-77`(1) — **who published this**, when the list has more than one
        // answer. Drawn after the description so the card's own words come
        // first: the app is what a person is choosing, and its provenance is
        // the footnote (`DESIGN-2026-11-05-b` §3's display rule).
        //
        // ⚠ **Nothing here is the publisher's own claim about itself** — R15.
        // `PublisherLine` carries the arm and its own sentence; this adds the
        // diagnostic attribute, which is what a browser gate can read (the
        // sentence is translated in thirty locales and the word is not).
        if let Some(line) = publisher_lines.get(&e.publisher) {
            let pub_el = util::create_element("div");
            util::set_attr(&pub_el, "style", crate::shell::dom::theme::APP_CARD_SOURCE);
            util::set_text(&pub_el, &line.text());
            let _ = pub_el.set_attribute("data-publisher-line", line.word());
            util::append(&foot, &pub_el);
        }
        let install = e.install.and_then(install_mark);
        if e.mark.is_some() || install.is_some() {
            let row = util::create_element("div");
            util::set_attr(&row, "style", crate::shell::dom::theme::APP_LABEL_ROW);
            if let Some(mark) = e.mark {
                util::append(&row, &crate::shell::dom::components::state_mark(&crate::i18n::t(mark.label_key(), &[]), mark.word()));
            }
            if let Some(m) = install {
                util::append(&row, &m);
            }
            util::append(&foot, &row);
        }
        if foot.child_element_count() > 0 {
            util::append(&card, &foot);
        }

        // The selection vocabulary comes from the model that reads it back
        // (`apps::launcher::find`), never from a format string here.
        let selection = crate::domain::apps::launcher::selection_key(set, &e.id, &e.publisher);
        ctx.on_window_event(&card, "click", SELECT_EVENT, &selection);

        // ⭐ **The way in — a SIBLING of the card, never a child** (`B-77`(2)).
        //
        // Pressing the card still opens the app, because *most people just want
        // the software*; *Details* is the second affordance the operator was
        // looking for when they said it is *"not clear how to actually dig into
        // it or control it"*. ⛔ It cannot be inside the card: the card IS a
        // `<button>`, a button inside a button is invalid markup whose inner
        // click a browser may or may not deliver, and every tile selector in
        // `tests/e2e_worker.rs` is `button.app-card`.
        //
        // The holder, not the card, is the grid item — so `grid-auto-rows:1fr`
        // still stretches every tile in a row to the tallest.
        if chrome.details {
            let holder = util::create_element("div");
            util::set_attr(&holder, "style", crate::shell::dom::theme::APP_CARD_HOLDER);
            util::append(&holder, &card);
            // ⭐ In the card's corner, over it, not a bar under it (`B-257`
            // U4: *"the details little thing takes over a whole row"*). The
            // glyph is the label a person sees; the accessible name is the word.
            let label = crate::i18n::t("apps.details", &[]);
            let details = crate::shell::dom::components::button_value(
                ctx,
                "\u{24d8}",
                crate::shell::dom::components::ButtonKind::Small,
                crate::shell::views::games::DETAIL_EVENT,
                &selection,
            );
            util::set_attr(&details, "style", crate::shell::dom::theme::APP_CARD_INFO);
            util::set_attr(&details, "aria-label", &label);
            util::set_attr(&details, "title", &label);
            // Marks it a control rather than a tile, for anything scanning the
            // grid's buttons — the same reason the Saves entry carries one.
            util::set_attr(&details, "data-control", "details");
            // Which app, for a gate that has to pick one.
            util::set_attr(&details, "data-selection", &selection);
            util::append(&holder, &details);
            // Keyed: a catalog landing or a search narrowing moves the tiles,
            // and a focused tile must stay its app (`B-270`).
            util::set_attr(&holder, "data-key", &format!("app-{selection}"));
            util::append(&grid, &holder);
        } else {
            util::set_attr(&card, "data-key", &format!("app-{selection}"));
            util::append(&grid, &card);
        }
    }
    if drawn == 0 {
        // The search AND the chip leave nothing — say so rather than draw an
        // empty grid nobody can explain.
        let hint = util::create_element("div");
        util::set_attr(&hint, "style", crate::shell::dom::theme::HINT);
        util::set_text(&hint, empty_msg);
        util::append(&wrap, &hint);
    } else {
        util::set_attr(&grid, "data-key", "apps-tiles");
        util::append(&wrap, &grid);
    }
    util::append(container, &wrap);
}

/// The search row: one draft-tracked box (`components::text_input`) whose
/// every keystroke is a window event, so the grid narrows as a person types.
/// Files' search box is the same shape (`dom::files::render_toolbar`).
fn search_row(ctx: &DomCtx, query: &str) -> (Element, Element) {
    use crate::shell::dom::components;
    let row = util::create_element("div");
    util::set_attr(&row, "style", crate::shell::dom::theme::APP_SEARCH_ROW);
    let placeholder = crate::i18n::t("apps.search_placeholder", &[]);
    let input = components::text_input(ctx, crate::shell::views::games::SEARCH_FIELD, query, &placeholder);
    input.set_attribute("type", "search").ok();
    input.set_attribute("aria-label", &placeholder).ok();
    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        ctx.listen(&input, "input", move |ev| {
            let value = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id,
                event: crate::shell::views::games::SEARCH_EVENT.into(),
                value,
            });
            rp();
        });
    }
    util::append(&row, &input);
    // Opening Apps lands the cursor here, so a person can type to filter
    // without a click (operator, 12-03). Once per window, never on a rebuild,
    // and only when nobody holds focus — the Shell prompt's rule (`B-237`).
    util::focus_once_per_window(&input);
    // …and where *showing* an open Apps puts it (`DomRenderer::show_window`,
    // Alt+A on an Apps already open).
    util::set_attr(&input, "data-window-primary", "");
    (row, input)
}

/// **The player's place, when the app a person picked cannot be run** — with
/// the reason, and the way back.
///
/// ⛔ Reachable only on the §2 arm, and that is the point of the arm: a
/// *release* can say things a host must refuse — a `payload_kind` this host
/// holds and does not run (R4), a `requires` word we do not know (APP-12, and
/// `requires` is a `Result` for exactly this reason), bytes rebound at a
/// release path (R2), somebody else's app under the right name (R1). The
/// deployed catalog entry cannot say any of them, so it has no equivalent
/// surface — it just runs.
///
/// ⚠ **A fetch in flight is NOT this surface.** *"Not here yet"* renders the
/// grid, exactly as a missing bundle always has; this is for an answer, not for
/// a wait (`AP40`: two facts, two places).
pub fn render_refusal(container: &Element, ctx: &DomCtx, back_label: &str, name: &str, why: &str) {
    util::clear_children(container);
    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", crate::shell::dom::theme::PANEL_SURFACE);

    let row = crate::shell::dom::components::filter_bar();
    util::append(
        &row,
        &crate::shell::dom::components::button_value(
            ctx,
            &format!("\u{2190} {back_label}"),
            crate::shell::dom::components::ButtonKind::Small,
            SELECT_EVENT,
            // The grid — the same empty selection the player's back button
            // emits.
            "",
        ),
    );
    util::append(&wrap, &row);

    let title = util::create_element("div");
    util::set_attr(&title, "style", crate::shell::dom::theme::PANEL_TITLE);
    util::set_text(&title, name);
    util::append(&wrap, &title);

    util::append(
        &wrap,
        &crate::shell::dom::components::error(&crate::i18n::t(
            "apphost.cannot_run",
            &[("program", name), ("reason", why)],
        )),
    );
    util::append(container, &wrap);
}

/// An app a person picked that is not here yet — its release, its payload or
/// its save is still arriving (`B-238`). Shaped like [`render_refusal`], with
/// the same way back, so the press is answered in the frame that sees it
/// rather than by the unchanged grid it was made from. The write that lands
/// the bytes marks the window dirty, and the next render mounts the player.
pub fn render_opening(container: &Element, ctx: &DomCtx, back_label: &str, name: &str) {
    use crate::shell::dom::components;
    util::clear_children(container);
    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", crate::shell::dom::theme::PANEL_SURFACE);
    util::set_attr(&wrap, "data-field", "app-opening");
    util::set_attr(&wrap, "aria-busy", "true");

    let row = components::filter_bar();
    util::append(
        &row,
        &components::button_value(ctx, &format!("\u{2190} {back_label}"), components::ButtonKind::Small, SELECT_EVENT, ""),
    );
    util::append(&wrap, &row);

    let title = util::create_element("div");
    util::set_attr(&title, "style", crate::shell::dom::theme::PANEL_TITLE);
    util::set_text(&title, name);
    util::append(&wrap, &title);

    util::append(&wrap, &components::loading(&crate::i18n::t("apps.opening", &[("app", name)])));
    util::append(container, &wrap);
}

/// The launcher's control row: the category chips, then the way into the Saves
/// panel.
///
/// One row for both, because both are launcher-level controls — and because the
/// chips can legitimately be absent (a catalog with one category renders none)
/// while Saves never is, so a chips-only row would sometimes vanish and take
/// the entry point with it. Built from the shared filter atoms
/// (`components::filter_bar` / `filter_chip`) so it cannot drift from any other
/// filter in the app.
/// ⭐ **The filters, as one row of selects** (`B-257` U3, design (b) §2) —
/// *Publisher* and *Tag*, each sized to its options, and the debug checkbox.
/// A select holds every tag a list carries without a row of boxes per word.
/// `None` when there is nothing to filter by.
///
/// The Tag select's options are [`crate::domain::apps::category::chips_for`]'s
/// keys in its order (*All*, the coarse shelves, then the tag words by count),
/// so the select and the grid's [`crate::domain::apps::category::admits`] read
/// one vocabulary; its counts are the chips' (`AP83`).
fn filter_row(
    ctx: &DomCtx,
    chips: &[crate::domain::apps::category::Chip],
    filter: &str,
    publishers: &[crate::domain::apps::sources::PublisherChip],
    publisher_filter: &str,
    debug: Option<DebugToggle>,
    layout: Option<Layout>,
) -> Option<Element> {
    use crate::domain::apps::category::ALL;
    use crate::shell::dom::components;
    let counted = |label: &str, n: usize| crate::i18n::t("apps.filter.counted", &[("label", label), ("count", &n.to_string())]);
    let row = util::create_element("div");
    util::set_attr(&row, "style", crate::shell::dom::theme::APP_FILTER_ROW);
    let mut any = false;
    if publishers.len() >= 2 {
        let total = publishers.iter().map(|p| p.count).sum();
        let mut options = vec![(String::new(), counted(&crate::i18n::t("apps.filter.all_publishers", &[]), total))];
        options.extend(publishers.iter().map(|p| (p.publisher.clone(), counted(&p.label, p.count))));
        let refs: Vec<(&str, &str)> = options.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
        let sel = components::select_inline(ctx, &refs, publisher_filter, crate::shell::views::games::PUBLISHER_FILTER_EVENT);
        util::set_attr(&sel, "data-field", "apps-publisher-filter");
        // Each control keyed: the publisher select appears when a second catalog
        // lands, and must not take over an open tag select (`B-270`).
        util::set_attr(&sel, "data-key", "apps-publisher-filter");
        util::set_attr(&sel, "aria-label", &crate::i18n::t("apps.filter.by_publisher", &[]));
        util::append(&row, &sel);
        any = true;
    }
    if !chips.is_empty() {
        // An empty persisted filter means "no filter", which is *All*.
        let active = if filter.is_empty() { ALL } else { filter };
        let options: Vec<(&str, String)> = chips
            .iter()
            .map(|chip| {
                // A tag is labelled with the publisher's word as it is; a
                // coarse shelf (and *All tags*) with its translated name.
                let label = match crate::domain::apps::category::tag_word(&chip.key) {
                    Some(word) => word.to_string(),
                    None => crate::i18n::t(&format!("apps.filter.{}", chip.key), &[]),
                };
                (chip.key.as_str(), counted(&label, chip.count))
            })
            .collect();
        let refs: Vec<(&str, &str)> = options.iter().map(|(v, l)| (*v, l.as_str())).collect();
        let sel = components::select_inline(ctx, &refs, active, FILTER_EVENT);
        util::set_attr(&sel, "data-field", "apps-tag-filter");
        util::set_attr(&sel, "data-key", "apps-tag-filter");
        util::set_attr(&sel, "aria-label", &crate::i18n::t("apps.filter.by_tag", &[]));
        util::append(&row, &sel);
        any = true;
    }
    // ⭐ `maturity:debug` apps are out of the default view; this asks for
    // them (`B-146` §5). Drawn only when there are some to add.
    if let Some(d) = debug.filter(|d| d.count > 0) {
        let cb = components::checkbox(
            ctx,
            "apps-show-debug",
            d.shown,
            crate::shell::views::games::DEBUG_EVENT,
            &counted(&crate::i18n::t("apps.show_debug", &[]), d.count),
        );
        util::set_attr(&cb, "data-control", "debug");
        util::set_attr(&cb, "data-key", "apps-debug");
        util::append(&row, &cb);
        any = true;
    }
    // ⭐ *Icons* · *List* (`B-257` U5) — a view select, as the Access Log's.
    if let Some(layout) = layout {
        let icons = crate::i18n::t("apps.layout_icons", &[]);
        let list = crate::i18n::t("apps.layout_list", &[]);
        let sel = components::select_inline(
            ctx,
            &[("", icons.as_str()), ("list", list.as_str())],
            if layout == Layout::List { "list" } else { "" },
            crate::shell::views::games::LAYOUT_EVENT,
        );
        util::set_attr(&sel, "data-field", "apps-layout");
        util::set_attr(&sel, "data-key", "apps-layout");
        util::set_attr(&sel, "aria-label", &crate::i18n::t("apps.layout_label", &[]));
        util::append(&row, &sel);
        any = true;
    }
    any.then_some(row)
}

/// ⭐ `maturity:labs` / `maturity:debug` — marked (`B-146` §5), on a card
/// beside the name and in the List's State column. The word is translated;
/// `data-maturity` is the gate's.
fn maturity_pill(e: &GridCard) -> Option<Element> {
    let maturity = crate::domain::apps::facets::maturity(&e.tags);
    let key = maturity.marker_key()?;
    let m = util::create_element("span");
    util::set_attr(&m, "style", crate::shell::dom::theme::APP_CARD_MATURITY);
    util::set_attr(&m, "data-maturity", maturity.word());
    util::set_text(&m, &crate::i18n::t(key, &[]));
    Some(m)
}

/// ⭐ **The List — the detailed view is the table** (`B-257` U5, design (b) §4).
///
/// `components::table`, so below the narrow width every row stacks into a
/// card labelled by its headers (S9): the detailed card on a phone is this
/// table, with no code of its own. The name opens the app (the card's own
/// event, so the two cannot drift); every word is a button that sets the Tag
/// filter; *Details* is the trailing action (S7). The Publisher column is drawn
/// only when the list has more than one publisher, as the card's line is.
fn list_table(
    ctx: &DomCtx,
    cards: &[&GridCard],
    publisher_lines: &std::collections::BTreeMap<String, crate::domain::apps::sources::PublisherLine>,
    chrome: crate::shell::views::games::stage::LauncherChrome,
) -> Element {
    use crate::shell::dom::components;
    use crate::shell::dom::theme;
    let show_publisher = !publisher_lines.is_empty();
    // A State column only where some row has a state to show — on the
    // person's own list nothing is marked, and an empty labelled cell in every
    // stacked row is noise.
    let show_state = cards.iter().any(|e| {
        e.mark.is_some() || e.install.and_then(install_mark).is_some() || crate::domain::apps::facets::maturity(&e.tags).marker_key().is_some()
    });
    let mut headers = vec![crate::i18n::t("apps.col_app", &[])];
    if show_publisher {
        headers.push(crate::i18n::t("apps.f_publisher", &[]));
    }
    headers.push(crate::i18n::t("apps.col_tags", &[]));
    if show_state {
        headers.push(crate::i18n::t("apps.col_state", &[]));
    }
    if chrome.details {
        headers.push(String::new());
    }
    let refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let (wrap, body) = components::table(&refs);
    util::set_attr(&wrap, "data-field", "apps-list");
    for e in cards {
        let selection = crate::domain::apps::launcher::selection_key(e.set, &e.id, &e.publisher);
        let mut cells = Vec::new();

        let (fg, bg) = accent_for(&e.id);
        let app = util::create_element("div");
        util::set_attr(&app, "style", theme::APP_ROW_APP);
        util::append(&app, &icon_badge(e, &fg, &bg, BADGE_ROW));
        let text = util::create_element("div");
        util::set_attr(&text, "style", theme::APP_ROW_TEXT);
        let open = components::button_value(ctx, &e.name, components::ButtonKind::Plain, SELECT_EVENT, &selection);
        util::set_attr(&open, "data-field", "apps-row-open");
        util::append(&text, &open);
        if !e.description.is_empty() {
            let desc = util::create_element("div");
            util::set_attr(&desc, "style", theme::HINT);
            util::set_text(&desc, &e.description);
            util::append(&text, &desc);
        }
        util::append(&app, &text);
        cells.push(components::td(&app));

        if show_publisher {
            cells.push(components::td_text(&publisher_lines.get(&e.publisher).map(|l| l.text()).unwrap_or_default()));
        }

        let words = util::create_element("div");
        util::set_attr(&words, "style", theme::APP_LABEL_ROW);
        for w in crate::domain::apps::facets::shown_tags(&e.tags, e.category.as_deref()) {
            util::append(&words, &components::tag_button(ctx, w, FILTER_EVENT, &crate::domain::apps::category::key_of_word(w)));
        }
        cells.push(components::td(&words));

        let state = util::create_element("div");
        util::set_attr(&state, "style", theme::APP_LABEL_ROW);
        if let Some(mark) = e.mark {
            util::append(&state, &components::state_mark(&crate::i18n::t(mark.label_key(), &[]), mark.word()));
        }
        if let Some(m) = e.install.and_then(install_mark) {
            util::append(&state, &m);
        }
        if let Some(m) = maturity_pill(e) {
            util::append(&state, &m);
        }
        if show_state {
            cells.push(components::td(&state));
        }

        if chrome.details {
            let details = components::button_value(
                ctx,
                &crate::i18n::t("apps.details", &[]),
                components::ButtonKind::Small,
                crate::shell::views::games::DETAIL_EVENT,
                &selection,
            );
            util::set_attr(&details, "data-control", "details");
            util::set_attr(&details, "data-selection", &selection);
            cells.push(components::td(&details));
        }
        let row = components::tr(cells);
        util::set_attr(&row, "data-selection", &selection);
        util::set_attr(&row, "data-key", &format!("app-{selection}"));
        util::append(&body, &row);
    }
    wrap
}

/// ⭐ **The scope tabs and the launcher-level panels** (`B-257` U3) — *My
/// apps* · *Search the registry* on the left (only where a registry is
/// pinned), *Saves* and *Where these come from* on the right (only on the
/// person's own list). With no tabs, `title` takes their place, and the second
/// value says so. `None` when the launcher offers neither.
fn scope_row(
    ctx: &DomCtx,
    chrome: crate::shell::views::games::stage::LauncherChrome,
    registry_pinned: bool,
    in_registry: bool,
    title: &str,
) -> Option<(Element, bool)> {
    use crate::shell::dom::components;
    let tabs = chrome.registry && registry_pinned;
    if !tabs && !chrome.saves && !chrome.sources {
        return None;
    }
    let row = util::create_element("div");
    util::set_attr(&row, "style", crate::shell::dom::theme::APP_SCOPE_ROW);
    if tabs {
        let mine = crate::i18n::t("apps.back_to_mine", &[]);
        let registry = crate::i18n::t("apps.search_registry", &[]);
        let strip = components::tabs(
            ctx,
            "apps-scope",
            &[
                // The empty subject — this profile's own estate.
                components::Tab { value: "", label: &mine, selected: !in_registry },
                components::Tab {
                    value: crate::domain::apps::sources::REGISTRY_SUBJECT,
                    label: &registry,
                    selected: in_registry,
                },
            ],
            crate::shell::views::games::SUBJECT_EVENT,
        );
        // The registry tab keeps the hook the sweep scripts click.
        if let Ok(Some(b)) = strip.query_selector(&format!("[data-tab=\"{}\"]", crate::domain::apps::sources::REGISTRY_SUBJECT)) {
            util::set_attr(&b, "data-control", "registry");
        }
        util::append(&row, &strip);
    } else {
        let title_el = util::create_element("div");
        util::set_attr(&title_el, "style", crate::shell::dom::theme::APP_SCOPE_TITLE);
        util::set_text(&title_el, title);
        util::append(&row, &title_el);
    }
    let panels = util::create_element("div");
    util::set_attr(&panels, "style", crate::shell::dom::theme::APP_SCOPE_PANELS);
    if chrome.saves {
        let saves = components::button_value(
            ctx,
            &crate::i18n::t("saves.open", &[]),
            components::ButtonKind::Small,
            crate::shell::views::games::SAVES_PANEL_EVENT,
            // NOT "" — an empty value is the CLOSE side of this event.
            "1",
        );
        // Marks it a control rather than an app card, for anything scanning
        // the window's buttons.
        util::set_attr(&saves, "data-control", "saves");
        util::append(&panels, &saves);
    }
    // ⭐ *How apps work* (`B-257` U7) — wherever the panels are, and in the
    // registry scope, which is where a person first meets strangers' apps.
    if chrome.saves || chrome.registry {
        let help = components::button_value(
            ctx,
            &crate::i18n::t("apps.help.open", &[]),
            components::ButtonKind::Small,
            crate::shell::views::games::HELP_PANEL_EVENT,
            // NOT "" — the empty value is the LEAVE side of this event.
            "1",
        );
        util::set_attr(&help, "data-control", "help");
        util::append(&panels, &help);
    }
    // ⭐ *Where these come from* — the accounting view (`B-77`(3)), only on
    // the person's own list: inside a publisher's catalog the question has one
    // answer, which the heading already gave.
    if chrome.sources {
        let sources = components::button_value(
            ctx,
            &crate::i18n::t("apps.sources_open", &[]),
            components::ButtonKind::Small,
            crate::shell::views::games::SOURCES_PANEL_EVENT,
            // NOT "" — the empty value is the LEAVE side of this event.
            "1",
        );
        util::set_attr(&sources, "data-control", "sources");
        util::append(&panels, &sources);
    }
    util::append(&row, &panels);
    Some((row, !tabs))
}

/// A stable (foreground, background-tint) color pair for a card, derived from
/// the app id. The **hue** is per-app (so the same app is always the same color
/// across renders/devices); **saturation, lightness and tint alpha** come from
/// theme tokens (`--app-card-*`) so the icon stays readable in both modes — a
/// bright dark-mode icon washes out on a light badge, so the light theme tunes
/// it darker. Literal fallbacks are the dark values → byte-identical when no
/// theme block is installed.
fn accent_for(id: &str) -> (String, String) {
    let mut h: u32 = 2166136261; // FNV-ish; just needs to spread ids over the wheel
    for b in id.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    let hue = h % 360;
    (
        format!("hsl({hue}deg var(--app-card-s,70%) var(--app-card-l,68%))"),
        format!(
            "hsl({hue}deg var(--app-card-tint-s,60%) var(--app-card-tint-l,55%) \
             / var(--app-card-tint-a,0.16))"
        ),
    )
}

/// The card's icon badge: a colored rounded tile holding the app's sanitized SVG
/// icon, else its glyph emoji, else the first letter of its name. Always present
/// so every card has the same shape — no empty/ragged headers.
fn icon_badge(e: &GridCard, fg: &str, bg: &str, size: Badge) -> Element {
    let Badge { side, radius, glyph } = size;
    let badge = util::create_element("div");
    util::set_attr(
        &badge,
        "style",
        &format!(
            "flex:0 0 auto;width:{side}px;height:{side}px;border-radius:{radius}px;\
             display:flex;align-items:center;justify-content:center;\
             background:{bg};color:{fg};font-size:{glyph}px;line-height:1;"
        ),
    );
    util::append(&badge, &icon_inner(e, fg, glyph));
    badge
}

/// A badge's measures: the tile, its corner, and the glyph inside it (an SVG
/// icon is drawn at the glyph's size too).
#[derive(Clone, Copy)]
struct Badge {
    side: u32,
    radius: u32,
    glyph: u32,
}

/// The Icons card's badge — the view is named for it, so it leads the card
/// (`B-257` 12-02 (d): the operator, twice, *"the icons need to be bigger"*).
const BADGE_CARD: Badge = Badge { side: 60, radius: 15, glyph: 34 };
/// The List's badge: a row's lead, sized to the row's two lines of text.
const BADGE_ROW: Badge = Badge { side: 42, radius: 11, glyph: 23 };

/// The glyph/svg/letter that sits inside [`icon_badge`].
fn icon_inner(e: &GridCard, fg: &str, px: u32) -> Element {
    if let Some(body) = e.icon.as_deref() {
        if let Some(svg) = build_icon_svg(body, px) {
            return svg;
        }
    }
    let span = util::create_element("span");
    util::set_attr(&span, "style", "line-height:1;");
    if let Some(glyph) = e.glyph.as_deref().filter(|g| !g.is_empty()) {
        util::set_text(&span, glyph);
    } else {
        // Letter fallback: first char of the name, in the card's accent color.
        let letter = e.name.chars().next().unwrap_or('?').to_uppercase().to_string();
        util::set_attr(&span, "style", &format!("line-height:1;font-weight:700;color:{fg};"));
        util::set_text(&span, &letter);
    }
    span
}

/// Build a `px`-square `<svg>` from a catalog icon body (inline SVG inner-markup,
/// drawn in `currentColor`), or `None` for an empty body. The body is
/// **attacker-controllable** (a foreign catalog fetched off a registered
/// origin) and rendered in our (non-sandboxed) page, so it is sanitized: an
/// innerHTML-inserted `<script>` never runs, but SVG `onload` / SMIL handlers
/// and `javascript:` refs do — [`sanitize_svg`] strips them.
fn build_icon_svg(body: &str, px: u32) -> Option<Element> {
    if body.trim().is_empty() {
        return None;
    }
    const SVG_NS: &str = "http://www.w3.org/2000/svg";
    let svg = util::document()
        .create_element_ns(Some(SVG_NS), "svg")
        .ok()?;
    let _ = svg.set_attribute("viewBox", "0 0 24 24");
    let _ = svg.set_attribute("width", &px.to_string());
    let _ = svg.set_attribute("height", &px.to_string());
    let _ = svg.set_attribute("aria-hidden", "true");
    // Inherit the badge's accent color (app bodies draw in `currentColor`).
    let _ = svg.set_attribute("style", "flex:0 0 auto;color:currentColor;");
    // Children of an SVG-namespaced context element parse into the SVG namespace.
    svg.set_inner_html(body);
    sanitize_svg(&svg);
    Some(svg)
}

/// Strip script-y vectors from an icon `<svg>` after its body was inserted:
/// drop disallowed elements (script / external-ref / SMIL-handler / nested
/// content), and remove every event-handler (`on*`) attribute and any
/// `javascript:`-bearing attribute from what remains.
fn sanitize_svg(root: &Element) {
    const DENY_TAGS: &[&str] = &[
        "script",
        "foreignobject",
        "a",
        "image",
        "use",
        "iframe",
        "animate",
        "animatetransform",
        "animatemotion",
        "set",
        "style",
    ];
    let Ok(all) = root.query_selector_all("*") else {
        return;
    };
    for i in 0..all.length() {
        let Some(node) = all.item(i) else { continue };
        let Ok(el) = node.dyn_into::<Element>() else { continue };
        // SVG tag names are case-sensitive (e.g. `foreignObject`); normalize.
        if DENY_TAGS.contains(&el.tag_name().to_lowercase().as_str()) {
            el.remove();
            continue;
        }
        let names = el.get_attribute_names();
        for j in 0..names.length() {
            let Some(name) = names.get(j).as_string() else { continue };
            let lname = name.to_lowercase();
            let is_handler = lname.starts_with("on");
            let is_js_ref = el
                .get_attribute(&name)
                .map(|v| v.to_lowercase().replace(char::is_whitespace, "").contains("javascript:"))
                .unwrap_or(false);
            if is_handler || is_js_ref {
                let _ = el.remove_attribute(&name);
            }
        }
    }
}

// `AppDelivery` and the sandbox token sets live in `crate::domain::apps::app_sandbox`, which is
// NATIVE. They were here, in a `cfg(target_arch = "wasm32")` module, and the only
// thing that could see them was a Selenium run — which is how a token
// `EMBEDDING.md` §5 documents as required stayed missing for two months with
// every gate green. Re-exported so no call site changed.
pub use crate::domain::apps::app_sandbox::AppDelivery;
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// Fixed inputs the host loop needs for one loaded app.
pub struct GamesHostConfig {
    /// The peer whose tree holds this app's save-state.
    pub peer_id: String,
    /// The app-set (`games`/`apps`) — **presentation only** since `S-1`: the
    /// stage caps and nothing else. State is keyed by [`Self::state_key`].
    pub set: String,
    /// ⭐ R12's `{id}-{h}` (`S-1`) — what this app's save is written under.
    pub state_key: String,
    /// The label heading the back button ("← Apps") — the launcher's own title,
    /// not the set's: one window now hosts both sets, and a running game
    /// returning to "← Games" would name a window that no longer exists.
    pub back_label: String,
    /// The selected app's preferred-size hint (catalog `size`), or `None` for
    /// the per-set default. Drives the stage caps via [`stage_style`].
    pub size: Option<AppSize>,
    /// The app/game id (the save key, the iframe title).
    pub game_id: String,
    /// Display name for the player header.
    pub game_name: String,
    /// The self-contained bundle HTML — used as the iframe `srcdoc` when
    /// `delivery` is [`AppDelivery::Srcdoc`]; ignored for [`AppDelivery::Src`].
    pub bundle_html: String,
    /// The network reach **granted** to this app (catalog `reach`, §7 of
    /// `PROPOSAL-APP-CONVENTION-APPLICATION`). The frame derives its
    /// content-security policy from this and nothing else, so the default —
    /// [`Reach::DENY`](crate::domain::apps::app_reach::Reach::DENY) — is an app that cannot
    /// contact the network at all.
    ///
    /// ⚠ **Granted, not declared.** Today the two are the same value because
    /// there is no consent surface yet; when there is one, this field is what
    /// it writes, and `app_reach` does not need to change.
    pub reach: crate::domain::apps::app_reach::Reach,
    /// The **code capabilities** granted to this app (catalog `x-eval` today,
    /// §2.1 `requires` when it lands). The default —
    /// [`Requires::NONE`](crate::domain::apps::app_reach::Requires::NONE) — is an app that
    /// cannot turn a runtime string into code; 50 of the 52 built bundles are
    /// that, and the two that are not say so in their manifest.
    ///
    /// ⚠ **Granted, not declared**, exactly as for [`Self::reach`] — the same
    /// consent surface writes both, and `B-58` is where it has to be visible.
    pub requires: crate::domain::apps::app_reach::Requires,
    /// Whether this payload came from a §2.1 `release` (whose `requires`
    /// decides the `script-src` shape) or from a legacy `app/app-catalog`
    /// entry, which cannot declare one.
    ///
    /// ⏳ Only the call site knows, which is why it is a field and not a
    /// derivation — see
    /// [`ScriptSources::legacy_catalog_cutover`](crate::domain::apps::app_reach::ScriptSources::legacy_catalog_cutover).
    pub script_posture: crate::domain::apps::app_reach::ScriptPosture,
    /// How `bundle_html` (or a served URL) reaches the iframe. See [`AppDelivery`].
    pub delivery: AppDelivery,
    /// The opaque saved-state JSON read at render time (empty = none).
    pub init_state: String,
    /// Content hash of the live save read at open, if any — seeds the
    /// retention ring so the first reclaim drops the prior session's blob.
    pub init_save_hash: Option<entity_hash::Hash>,
    /// The app declared the file verbs (`x-files`, see [`crate::domain::apps::app_files`]).
    /// `false` draws no file control and drops every `x-file` message, so an
    /// app that did not opt in runs against exactly the host it always had.
    pub files: bool,
    /// Where the app's declared asset bundles come from (`x-assets`, see
    /// [`crate::domain::apps::assets`]). `None` — or an empty bundle list — and the app
    /// runs against exactly the host it always had.
    pub assets: Option<crate::domain::apps::assets::AssetSource>,
    /// Where the app's working files are kept (`x-workspace`, see
    /// [`crate::domain::apps::workspace`]). `None` and the app runs against exactly the
    /// host it always had.
    pub workspace: Option<crate::domain::apps::workspace::WorkspaceSource>,
    /// The person's files (`x-fs`, see [`crate::domain::apps::app_fs`]). `None` and the app is
    /// offered none — it uses the device's own picker and downloads.
    pub fs: Option<crate::domain::apps::app_fs::FsSource>,
    /// The hand between apps (`x-hand`, see [`crate::domain::apps::app_hand`]):
    /// this app's own declarations. `None` and the app is offered none.
    pub hand: Option<crate::domain::apps::app_hand::HandApp>,
    /// The window's size key while this app runs ([`crate::shell::windowing::window_size::size_key`])
    /// — what the player files a fitted height under. It must be the key the
    /// renderer's reconcile computes for the same window, or a fit is never
    /// applied.
    pub size_key: String,
}

/// The host loop's lifetime-bound state, kept alive by the window. Beyond the
/// `message` listener it carries the save-state debounce machinery so the
/// window can flush a pending write (and cancel the timer) on teardown — see
/// [`remove_listener`].
pub struct HostListener {
    /// The `window` `message` listener (removed by [`remove_listener`]).
    message: Closure<dyn FnMut(web_sys::Event)>,
    /// Live `setTimeout` handle for the pending debounced flush (or `None`).
    timer_id: Rc<Cell<Option<i32>>>,
    /// Keeps the current debounce-timer callback alive until it fires.
    _timer_cb: Rc<RefCell<Option<Closure<dyn FnMut()>>>>,
    /// Persist any pending save immediately (put + retention reclaim). Called
    /// on the debounce timer AND on teardown so the latest save is never lost.
    flush: Rc<dyn Fn()>,
    /// Watches the frame's size so a fitted window follows a width change.
    /// Disconnected on teardown — its callback is owned here, and an observer
    /// that outlived it would call a dropped closure.
    resize: Option<(web_sys::ResizeObserver, Closure<dyn FnMut()>)>,
    /// The person's files for this app (`x-fs`), when it declared them and this
    /// arm can host them. Polled from the window's frame tick for its watches.
    fs: Option<Rc<crate::shell::dom::app_fs::FsHost>>,
    /// The hand between apps (`x-hand`), when the app declared it and this arm
    /// can host it. Polled with `fs`, closed on teardown.
    hand: Option<Rc<crate::shell::dom::app_hand::HandHost>>,
    /// What this player is for ([`render_player`]'s `identity`) — a render with
    /// the same one keeps it ([`Self::is_live_for`]).
    identity: String,
    /// The player's root, kept by every redraw in place while it runs.
    wrapper: Element,
    /// ⭐ **The player's own listeners** (`B-270` option C): the back button, the
    /// bar's actions, the file verbs, the picker and the hand. The section's are
    /// freed on every redraw, and a kept player outlives redraws, so the session
    /// owns them and they go with it.
    closures: crate::shell::windowing::window::ClosureVec,
}

impl HostListener {
    /// ⭐ **This player is the one `identity` names, and it is still on screen**
    /// (`B-270` option C). Then a redraw keeps it ([`render_kept_player`]) rather
    /// than mint a new frame, which restarts the app. Off screen — a teardown
    /// (`?morph=0`) cleared the section — it is rebuilt.
    pub fn is_live_for(&self, identity: &str) -> bool {
        self.identity == identity && self.wrapper.is_connected()
    }

    /// Tell the app's `x-fs` watches what changed, and carry the hand's
    /// requests and answers (`x-hand`). Called every frame; cheap unless a
    /// watch is open and the person's files changed, or a hand record did.
    pub fn poll_fs(&self) {
        if let Some(fs) = &self.fs {
            fs.poll();
        }
        if let Some(hand) = &self.hand {
            hand.poll();
        }
    }
}

/// The player's layout rules (root-scoped `<style>`; see `GAMES_PLAYER_CSS`),
/// drawn the same by [`render_player`] and [`render_kept_player`].
fn append_player_style(container: &Element) {
    let style = util::create_element("style");
    util::set_text(&style, &format!("{GAMES_PLAYER_CSS}{}", crate::shell::dom::app_fs::PICKER_CSS));
    util::append(container, &style);
}

/// Mark `el` as the player's, kept by a redraw in place (`morph::KEEP`) and
/// keyed by what the player is for — so it only ever matches its own twin, and
/// app A's frame is never left under app B's session.
fn keep_as(el: &Element, part: &str, identity: &str) {
    util::set_attr(el, "data-key", &format!("{part}:{identity}")); // i18n-ignore — a key
    util::set_attr(el, crate::shell::dom::morph::KEEP, "");
}

/// ⭐ **A redraw of a window whose player is running** (`B-270` option C): the
/// player and its title-bar tools are drawn as empty kept twins of the live ones
/// (`morph::KEEP`), which a redraw in place leaves exactly as they are — the
/// frame, the app in it, full screen, the session's listeners. Nothing is read,
/// so a save or a release that is not ready cannot replace a running app with
/// *Opening…*.
pub fn render_kept_player(container: &Element, ctx: &DomCtx, listener: &HostListener) {
    append_player_style(container);
    let wrapper = util::create_element_with_class("div", "gm-player");
    keep_as(&wrapper, "gm-player", &listener.identity);
    util::append(container, &wrapper);
    if let Some(tools) = &ctx.header_tools {
        keep_as(tools, "gm-tools", &listener.identity);
    }
}

/// Render the player: a back bar + the sandboxed iframe running the bundle, with
/// the postMessage host loop. Returns the session for the window to own (drop →
/// removed via [`remove_listener`]).
///
/// `identity` is what the player is for — the window's to say, and a render
/// with the same one keeps this player ([`HostListener::is_live_for`]).
pub fn render_player(
    container: &Element,
    peers: &Peers,
    ctx: &DomCtx,
    cfg: &GamesHostConfig,
    identity: &str,
) -> Option<HostListener> {
    util::clear_children(container);

    // Every listener below is the session's, not the section's (`HostListener::closures`).
    let session = crate::shell::windowing::window::new_closure_vec();
    let ctx = &DomCtx { closures: session.clone(), ..ctx.clone() };

    append_player_style(container);

    // The player. Classed (not just inline-styled) because it is the element
    // that goes fullscreen, and the `:fullscreen` / `.gm-fs` rules need a hook.
    let wrapper = util::create_element_with_class("div", "gm-player");
    // Kept and keyed by its identity (`B-270` option C): the render that mounts a
    // player inserts it whole (no live twin has its key), so every element the
    // session below holds is the one on screen; every redraw after that keeps it.
    keep_as(&wrapper, "gm-player", identity);
    util::set_attr(
        &wrapper,
        "style",
        "display:flex;flex-direction:column;height:100%;width:100%;overflow:hidden;\
         background:var(--bg, #101018);",
    );

    // ⭐ ONE bar (`B-249`): in a window, the player's controls go in the window's
    // own title bar (`DomCtx::header_tools`) — the operator's desk of shells and
    // editors lost ~94 px per window to a title bar, this bar and the stage's
    // padding. The header already names the app (`.win-app`), so the name is not
    // repeated, and every action is a glyph with its words in `title` and
    // `aria-label`. With no header (a surface without windows) the old bar is
    // drawn. `gm-bar` / `gm-back` / `gm-name`: the narrow rules in GAMES_PLAYER_CSS.
    let in_header = ctx.header_tools.clone();
    let bar = match &in_header {
        Some(tools) => {
            util::clear_children(tools);
            // Kept with the player: its buttons are the session's.
            keep_as(tools, "gm-tools", identity);
            tools.clone()
        }
        None => {
            let bar = util::create_element_with_class("div", "gm-bar"); // i18n-ignore — CSS class names
            util::set_attr(
                &bar,
                "style",
                "display:flex;align-items:center;gap:12px;flex-shrink:0;\
                 padding:8px 14px;border-bottom:1px solid var(--border, #2a2a3e);\
                 background:var(--surface, #15151f);\
                 font-family:system-ui,-apple-system,sans-serif;",
            );
            bar
        }
    };
    let compact = in_header.is_some();
    // A glyph button: the words go where a pointer and a screen reader find them.
    let glyph = |el: &Element, glyph: &str, words: &str| {
        util::set_text(el, glyph);
        util::set_attr(el, "title", words);
        util::set_attr(el, "aria-label", words);
    };
    let back = util::create_element("button");
    util::set_attr(&back, "class", "gm-back"); // i18n-ignore — CSS class names
    util::set_attr(
        &back,
        "style",
        "cursor:pointer;padding:5px 12px;border-radius:6px;\
         border:1px solid var(--border, #2a2a3e);\
         background:var(--surface-hover, #22223a);color:var(--text, #e2e2ea);\
         font-family:inherit;font-size:13px;",
    );
    if compact {
        util::set_attr(&back, "class", "gm-back gm-bar-btn gm-icon"); // i18n-ignore — CSS class names
        let _ = back.remove_attribute("style");
        glyph(&back, "←", &format!("← {}", cfg.back_label));
    } else {
        util::set_text(&back, &format!("← {}", cfg.back_label));
    }
    ctx.on_window_event(&back, "click", SELECT_EVENT, "");
    util::append(&bar, &back);
    if !compact {
        let name = util::create_element_with_class("div", "gm-name"); // i18n-ignore — CSS class names
        util::set_attr(&name, "style", "font-size:14px;font-weight:600;color:var(--text, #e2e2ea);");
        util::set_text(&name, &cfg.game_name);
        util::append(&bar, &name);
    }

    // The two size controls. Both are pure CSS-class flips / a Fullscreen API
    // call — NO action / dirty-mark / rebuild, so the running iframe (and the
    // app's in-memory state) is never torn down. Labelled and wired below, once
    // `stage_area` exists; created here so they land in the bar in order.
    //
    //   ⤢ Expand      — the stage fills the WINDOW.
    //   ⛶ Full screen — the player fills the SCREEN, dropping the window header
    //                   and the browser's own chrome with it. On a laptop that
    //                   is most of the vertical space a game was missing.
    let actions = util::create_element_with_class("div", "gm-bar-actions");

    // ⤢ Expand is gone (`B-249`): the stage is always full-bleed — the operator's
    // *"expand barely expands"* (it only dropped 16 px of padding and a border).
    // Kept as a detached element so `paint` below stays one derivation.
    let expand_btn = util::create_element_with_class("button", "gm-bar-btn gm-expand-btn");
    util::set_attr(&expand_btn, "type", "button");

    // Offered only where the engine will grant it. A WebView built without the
    // Fullscreen API would otherwise carry a button whose entire behaviour is
    // to press in silence — the operator-surface failure this repo keeps
    // meeting, and the reason `readiness` grades by measured consequence.
    let fullscreen_available = util::fullscreen_supported();
    let full_btn = util::create_element_with_class(
        "button",
        if compact { "gm-bar-btn gm-full-btn gm-icon" } else { "gm-bar-btn gm-full-btn" }, // i18n-ignore — CSS class names
    );
    util::set_attr(&full_btn, "type", "button");
    if fullscreen_available {
        util::append(&actions, &full_btn);
    }

    // ⤓ Fit — size the WINDOW so the app's whole screen shows at this width
    // (`crate::shell::windowing::window_size`). Hidden until the app says what its screen is
    // (`x-view`); an app that never does has nothing to fit.
    let fit_btn = util::create_element_with_class("button", "gm-bar-btn gm-fit-btn"); // i18n-ignore — CSS class names
    util::set_attr(&fit_btn, "type", "button");
    util::set_attr(&fit_btn, "data-field", "app-fit-screen");
    util::set_attr(&fit_btn, "hidden", "");
    if compact {
        util::set_attr(&fit_btn, "class", "gm-bar-btn gm-fit-btn gm-icon"); // i18n-ignore — CSS class names
        glyph(&fit_btn, "\u{2195}", &crate::i18n::t("tooltip.fit_screen", &[]));
    } else {
        util::set_text(&fit_btn, &format!("\u{2195} {}", crate::i18n::t("btn.fit_screen", &[])));
        util::set_attr(&fit_btn, "title", &crate::i18n::t("tooltip.fit_screen", &[]));
    }
    ctx.on_action(
        &fit_btn,
        "click",
        crate::shell::action::Action::SetWindowSize(ctx.window_id, Some(crate::shell::windowing::window_size::SizePref::Fit)),
    );
    util::append(&actions, &fit_btn);

    // File verbs — drawn ONLY for an app whose catalog entry opted in
    // (`x-files`, `crate::domain::apps::app_files`). Wired below once the frame exists.
    let file_ui = cfg.files.then(|| {
        // Visually hidden, not `display:none` (see the component for why).
        let input = crate::shell::dom::components::hidden_file_input("app-file-input");
        let btn = util::create_element_with_class("button", "gm-bar-btn gm-file-btn"); // i18n-ignore — CSS class names
        util::set_attr(&btn, "type", "button");
        util::set_attr(&btn, "data-field", "app-file-send");
        if compact {
            util::set_attr(&btn, "class", "gm-bar-btn gm-file-btn gm-icon"); // i18n-ignore — CSS class names
            glyph(&btn, "\u{1f4ce}", &crate::i18n::t("filetransfer.send_file", &[]));
        } else {
            util::set_text(&btn, &crate::i18n::t("filetransfer.send_file", &[]));
        }
        // The status line is the one place a file's fate is visible to a person.
        // Written DIRECTLY, never through a dirty mark: a section rebuild re-runs
        // this function, which replaces the iframe and restarts the app.
        let status = util::create_element_with_class("span", "gm-file-status"); // i18n-ignore — CSS class names
        util::set_attr(&status, "data-field", "app-file-status");
        util::set_attr(&status, "role", "status");
        util::append(&bar, &status);
        // Save the file the app just handed over to THIS device — the phone's
        // way out, one tap from where the person already is (File Transfer has
        // the same action for every offer). Hidden until a file is kept, then it
        // names the most recent one: `file_result` stamps the offer on it.
        let save = util::create_element_with_class("button", "gm-bar-btn gm-file-save"); // i18n-ignore — CSS class names
        util::set_attr(&save, "type", "button");
        util::set_attr(&save, "data-field", "app-file-save");
        util::set_attr(&save, "hidden", "");
        util::set_text(&save, &crate::i18n::t("filetransfer.save_to_device", &[]));
        util::append(&actions, &input);
        // An app we also offer `x-fs` asks for a file itself, through our picker
        // (`B-242`), so a bar button would be a second way to do one thing — and
        // on a phone it is the button that crowds the app's name out (`B-255`).
        // The input stays: the picker's *From this device…* uses it.
        if cfg.fs.is_none() {
            util::append(&actions, &btn);
        }
        util::append(&actions, &save);
        FileUi { input, btn, status, save }
    });

    util::append(&bar, &actions);
    if !compact {
        util::append(&wrapper, &bar);
    }

    // Scrollable, centering stage area (so a short window scrolls instead of
    // squashing the game, and a wide one centers it instead of stretching it).
    // Two levels, mirroring the reference host: the area centers a width-capped
    // column `stage`; the iframe `flex:1` fills the stage's (stretched) height.
    let stage_area = util::create_element_with_class("div", "gm-stage-area");
    // Per-axis size: the app's `size` hint, else the per-set default (games keep
    // the square-capped centered stage; tools fill). Driven via custom props.
    let stage = util::create_element_with_class("div", "gm-stage");
    util::set_attr(&stage, "style", &stage_style(cfg.size, cfg.set == GAMES_SET));

    let frame = util::create_element("iframe");
    // Sandbox by delivery / trust:
    //  - Srcdoc (a third-party JS app bundle): `allow-scripts` ONLY — opaque
    //    origin, no reach into our page/storage. Untrusted content stays walled.
    //  - Src (an L5 app = OUR stripped browser-rust payload): additionally
    //    `allow-same-origin`, so it can load its own multi-MB wasm without the
    //    opaque-origin CORS/CSP friction (which otherwise blocks it under the
    //    browser AND Tauri's `'self'` CSP). Safe here: the payload is our own
    //    code and its inner peer is memory-only (opens no IndexedDB). When L5
    //    hosts *untrusted* apps, this returns to opaque origin behind the
    //    sub-peer capability model (D21).
    //
    // `allow="fullscreen *"` IS delegated (2026-12-03), and two ⛶ coexist: the
    // player bar's takes the WHOLE app to the screen; the app's own takes ONE
    // of its elements (IPTV's single TV screen), which only the app can pick.
    // From 08-23 we withheld the second as a spoofing surface, while
    // entity-apps' contract asked for it from 10-25 — and a TV with our chrome
    // round it is the bug, not the safety (the operator). The engine bounds it:
    // a user gesture only, its own Esc notice, Esc always leaves. The reason
    // and the full delegation are `domain::apps::app_sandbox::FRAME_ALLOW`.
    // `allow-downloads` — added 2026-09-11, and the reason it is not optional is
    // that THE DOCUMENTED ALTERNATIVE IS NOT AVAILABLE TO US. `EMBEDDING.md` §5:
    //
    //   "Omitting it fails silently. The browser blocks the download with no
    //    error and no exception — `Entity.Export` cannot detect it, and the app
    //    cannot tell the user. So an export button will simply appear to do
    //    nothing. … prefer hiding export in your host UI over shipping a dead
    //    button."
    //
    // That advice assumes the HOST draws the export button. Ours does not — the
    // button is inside the bundle, so we cannot hide it, and "ship a dead
    // button" was therefore the only state we could be in. Five bundles call
    // `Entity.Export` (`pixel`, `sketch`, `algo-art`, `nature-lab`, `tiling` —
    // measured at entity-apps `ed9378b7`), i.e. every art app, i.e. exactly the
    // set whose entire output is a file.
    //
    // It does NOT weaken origin isolation the way `allow-same-origin` would: it
    // permits a download to be *initiated* and nothing else, so the worst it
    // buys a hostile bundle is prompting the user with a file save. That is a
    // real cost and a small one against a button that silently does nothing.
    //
    // ⚠ **This is a mitigation, not the answer.** It sends the bytes to the
    // browser's Downloads folder — a destination the entity tree cannot read,
    // the peer cannot serve and the run-environment cannot ingest, and on a
    // phone barely a destination at all. The answer is a file verb that returns
    // the bytes to the HOST, asked for in
    // `ROUTING-2026-09-11-q-entity-apps-…`; when that lands, this token stays
    // (it is the unhosted fallback path) and stops being the only route out.
    //
    // `Src` is deliberately unchanged: our own L5 payload has no download path
    // (grep: no `download`/`createObjectURL` in `src/shell/app_host/`), and adding a
    // token to the tier that already holds `allow-same-origin` deserves its own
    // measured reason rather than symmetry with this one.
    //
    // THE TOKENS THEMSELVES ARE IN `crate::domain::apps::app_sandbox`, gated by `make test`.
    // They are not spelled here, because the reason this defect lasted two
    // months is that they were only spelled somewhere no native test could read.
    let sandbox = crate::domain::apps::app_sandbox::sandbox_tokens(&cfg.delivery);
    util::set_attr(&frame, "sandbox", sandbox);
    // Permissions Policy — a DIFFERENT mechanism from `sandbox`, and the one
    // thing an app cannot grant itself. `screen-wake-lock` is denied in a frame
    // by default and only the embedder can delegate it; without this, an app
    // that keeps the screen awake (an idle-watchable game, a long AI turn)
    // runs perfectly, holds no lock, and the screen blanks — **with nothing to
    // report anywhere**, while the same bundle opened standalone works. That is
    // the shape that gets diagnosed as "the app".
    //
    // **The trailing `*` is load-bearing and the obvious spelling is inert.**
    // `allow="screen-wake-lock"` defaults its allowlist to `'src'` — the
    // origin of the frame's `src`. A sandboxed `srcdoc` frame has an **opaque**
    // origin and no `src` at all, so that allowlist matches nothing and the
    // request fails `NotAllowedError: A permissions policy does not allow
    // screen-wake-lock for the requesting document`. Measured across our two
    // tiers in Firefox 149:
    //
    //   sandbox                          allow                     granted
    //   allow-scripts                    (none)                    no
    //   allow-scripts                    screen-wake-lock          NO  ← the trap
    //   allow-scripts                    screen-wake-lock *        yes
    //   allow-scripts allow-same-origin  (none)                    yes
    //   allow-scripts allow-same-origin  screen-wake-lock          yes
    //
    // So `*` is not "grant it to everybody" here — **it is the only spelling
    // that names an opaque origin at all**; there is no token for one. The
    // delegation reaches this frame and its descendants (all inside the same
    // sandbox) and reaches nothing of the host page.
    //
    // Granted to **every** app rather than to a declared few: the manifest has
    // no machine-readable way to say it needs one, the failure is silent, and
    // the platform already bounds the grant — a screen wake lock is released
    // automatically when the document becomes hidden, so a backgrounded app
    // cannot hold your screen on. (That release is also why an app must re-take
    // it on `visibilitychange`; that half is the app's, and entity-apps' SDK
    // does it.) Contract: `entity-apps/docs/EMBEDDING.md` §5–§6.
    //
    // Nothing here works off a secure origin: measured on a plain-http LAN
    // address, `navigator.wakeLock` is **undefined** at every tier above and
    // this attribute is inert. That is the `pair-serve` / desktop-app-server
    // path, and only https (or localhost) fixes it.
    util::set_attr(&frame, "allow", crate::domain::apps::app_sandbox::FRAME_ALLOW);
    util::set_attr(&frame, "title", &cfg.game_id);
    util::set_attr(&frame, "class", "gm-frame");
    // Delivery: srcdoc keeps a self-contained bundle same-document (no fetch);
    // src loads a served loader shell that fetches its own (multi-MB) wasm — the
    // only way to carry an L5 WASM-entity-peer payload (review G1).
    //
    // THE NETWORK POLICY — a THIRD mechanism, after `sandbox` and `allow`.
    //
    // `sandbox` governs origin, scripts, downloads, forms, popups and
    // top-navigation and **does not govern outbound `fetch`**: an
    // opaque-origin frame can reach any CORS-permitting origin on the
    // internet, and until this line ours did. The derivation, the measured
    // floor and every reason are in `crate::domain::apps::app_reach`, which `make test`
    // reaches — the same reason the sandbox tokens live in `app_sandbox`.
    //
    // **Only the `Srcdoc` tier can be policed from here, and that is not a
    // shortcut.** A `<meta http-equiv>` policy is part of the document, so it
    // can be injected into a bundle we are already inlining. `Src` delivery
    // serves a URL from our own origin, where the document is a file on disk
    // and the only enforcement point is an HTTP response header — the
    // deployer's server, not us. So the L5 tier keeps the policy of the page
    // that serves it, and the asymmetry is real rather than an oversight:
    // gated by `only_the_inlined_tier_can_carry_a_policy`.
    match &cfg.delivery {
        AppDelivery::Srcdoc => util::set_attr(
            &frame,
            "srcdoc",
            &crate::domain::apps::app_reach::policed_document(
                &cfg.delivery,
                &cfg.bundle_html,
                &cfg.reach,
                &cfg.requires,
                cfg.script_posture,
            ),
        ),
        AppDelivery::Src(url) => util::set_attr(&frame, "src", url),
    }
    util::append(&stage, &frame);
    util::append(&stage_area, &stage);

    // Wire the size controls now that `stage_area` exists.
    //
    // One `paint` renders both buttons and the stage from the two facts that
    // decide them — is the engine showing us fullscreen *right now*, and what
    // did the user last choose for the windowed case. Everything else derives
    // (`views::games::stage::stage_chrome`, native-tested). State is DOM-side:
    // a fresh render starts collapsed and windowed.
    // Always full-bleed in the window (`B-249`); full screen is the one other state.
    let expanded_in_window = Rc::new(Cell::new(true));
    let paint: Rc<dyn Fn()> = {
        let wrapper = wrapper.clone();
        let area = stage_area.clone();
        let expand_btn = expand_btn.clone();
        let full_btn = full_btn.clone();
        let expanded_in_window = expanded_in_window.clone();
        Rc::new(move || {
            // Asked of the engine, never remembered from our own click: a
            // refused request and an Esc both have to land here truthfully.
            let chrome = crate::shell::views::games::stage::stage_chrome(
                util::is_fullscreen(&wrapper),
                expanded_in_window.get(),
            );
            area.set_class_name(if chrome.expanded {
                "gm-stage-area gm-expanded" // i18n-ignore — CSS class names
            } else {
                "gm-stage-area" // i18n-ignore — CSS class names
            });
            wrapper.set_class_name(if chrome.expand_offered {
                "gm-player" // i18n-ignore — CSS class names
            } else {
                "gm-player gm-fs" // i18n-ignore — CSS class names
            });
            let label = |glyph: &str, key: &str| format!("{glyph} {}", crate::i18n::t(key, &[]));
            let expand_glyph = if chrome.expand_label_key == "btn.collapse" { "⤡" } else { "⤢" };
            util::set_text(&expand_btn, &label(expand_glyph, chrome.expand_label_key));
            util::set_attr(&expand_btn, "title", &crate::i18n::t(chrome.expand_title_key, &[]));
            // ⛶ both ways — the label says which direction. In the title bar the
            // label is the button's `aria-label` and the glyph is all it shows.
            if compact {
                util::set_text(&full_btn, "\u{26f6}");
                util::set_attr(&full_btn, "aria-label", &label("\u{26f6}", chrome.full_label_key));
            } else {
                util::set_text(&full_btn, &label("\u{26f6}", chrome.full_label_key));
            }
            util::set_attr(&full_btn, "title", &crate::i18n::t(chrome.full_title_key, &[]));
        })
    };

    {
        let expanded_in_window = expanded_in_window.clone();
        let paint = paint.clone();
        ctx.listen(&expand_btn, "click", move |_| {
            expanded_in_window.set(!expanded_in_window.get());
            paint();
        });
    }

    if fullscreen_available {
        {
            let wrapper = wrapper.clone();
            ctx.listen(&full_btn, "click", move |_| {
                if util::is_fullscreen(&wrapper) {
                    util::exit_fullscreen();
                } else {
                    util::request_fullscreen(&wrapper);
                }
            });
        }
        // The press does NOT repaint — this does. `fullscreenchange` fires at
        // the element that entered or left, so the wrapper hears the grant, the
        // refusal (nothing fires) and the Esc the app never sees. Relabelling
        // on the click instead would leave the button lying about a request the
        // engine declined. Both spellings registered for a WebKitGTK old enough
        // to want the prefixed one; only whichever exists ever fires.
        for event in ["fullscreenchange", "webkitfullscreenchange"] {
            let paint = paint.clone();
            ctx.listen(&wrapper, event, move |_| paint());
        }
    }

    paint();

    util::append(&wrapper, &stage_area);
    util::append(container, &wrapper);
    let wrapper_for_listener = wrapper.clone();

    // Capture the frame directly (shadow-DOM: not findable via getElementById).
    let frame_iframe: web_sys::HtmlIFrameElement = match frame.dyn_into() {
        Ok(f) => f,
        Err(_) => return None,
    };

    // --- Fitting the window to the app's screen (`crate::shell::windowing::window_size`) --------
    // The player measures; the renderer applies. `refit` computes the section
    // height that shows the whole screen at the frame's current width and files
    // it under this window's size key; it asks for a frame only when the figure
    // changed, because the observer below fires on the very height it produces.
    let app_view: Rc<Cell<Option<crate::shell::windowing::window_size::AppView>>> = Rc::new(Cell::new(None));
    let refit: Rc<dyn Fn()> = {
        let (app_view, frame, wrapper) = (app_view.clone(), frame_iframe.clone(), wrapper.clone());
        let (key, wid, repaint) = (cfg.size_key.clone(), ctx.window_id, ctx.repaint.clone());
        Rc::new(move || {
            let Some(view) = app_view.get() else { return };
            // Fit is for the windowed case: full screen and maximized are the
            // screen's size, and measuring them would file the wrong height.
            if util::is_fullscreen(&wrapper) {
                return;
            }
            // Nor while the on-screen keyboard is up: the stage is clamped to the
            // visible area then, and that height is the keyboard's, not the app's.
            if crate::adapters::browser::keyboard_viewport::keyboard_open() {
                return;
            }
            let Ok(Some(section)) = frame.closest("section.window") else { return };
            if section.class_list().contains("maximized") {
                return;
            }
            let Some(section_h) = section.dyn_ref::<web_sys::HtmlElement>().map(|e| e.offset_height() as f64) else {
                return;
            };
            let (frame_w, frame_h) = (frame.client_width() as f64, frame.client_height() as f64);
            if frame_w <= 0.0 {
                return;
            }
            // The window area's visible height, less its own padding. Read at
            // each fit, deliberately NOT observed: on a phone the on-screen
            // keyboard shrinks the area, and a machine window that resized
            // itself every time the keyboard opened would be a worse bug than
            // the one this fixes.
            let room = section.parent_element().map(|a| a.client_height() as f64 - 8.0).unwrap_or(0.0);
            let px = crate::shell::windowing::window_size::fit_section_height(view, section_h, frame_w, frame_h, room);
            if crate::shell::windowing::window_size::set_fit(wid, &key, px) {
                let _ = frame.set_attribute("data-fit-px", &px.to_string());
                repaint();
            }
        })
    };
    // The frame's width is what a fit depends on; follow it. The same change
    // is the app's `viewport` (F-4): a rotation, a resize, full screen.
    let inited: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let viewport_last: Rc<Cell<Option<(i32, i32)>>> = Rc::new(Cell::new(None));
    // Light or dark, again whenever the app theme changes (`entity-apps` EMBEDDING §2: *if you never send it,
    // every app is dark*; `init` carries the first). Only once `init` has gone: the app reads it after.
    if let Some(w) = web_sys::window() {
        let (frame, inited) = (frame_iframe.clone(), inited.clone());
        util::listen_on(w.as_ref(), crate::base::theme_tokens::THEME_CHANGE_EVENT, move |_| {
            if inited.get() {
                post_scheme(&frame);
            }
        }, &ctx.closures);
    }
    let resize = {
        let refit = refit.clone();
        let (frame, inited, last) = (frame_iframe.clone(), inited.clone(), viewport_last.clone());
        let cb = Closure::wrap(Box::new(move || {
            refit();
            if inited.get() {
                post_viewport(&frame, &last);
            }
        }) as Box<dyn FnMut()>);
        web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()).ok().map(|o| {
            o.observe(&frame_iframe);
            (o, cb)
        })
    };
    {
        // Leaving full screen or the maximized surface changes nothing the
        // frame observer is guaranteed to see at the right moment; paint again.
        let refit = refit.clone();
        for event in ["fullscreenchange", "webkitfullscreenchange"] {
            let refit = refit.clone();
            ctx.listen(&wrapper, event, move |_| refit());
        }
    }

    if let Some(ui) = &file_ui {
        wire_file_picker(
            ctx,
            ui,
            &frame_iframe,
            peers
                .dispatch_handle(&cfg.peer_id)
                .ok_or_else(|| crate::domain::files::file_offer::not_routed_message(&cfg.peer_id)),
        );
    }
    let asset_host = cfg
        .assets
        .clone()
        .and_then(|source| crate::shell::dom::app_assets::AssetHost::mount(peers, &cfg.peer_id, source, &frame_iframe, ctx.window_id));
    let workspace_host = cfg
        .workspace
        .clone()
        .and_then(|source| crate::shell::dom::app_workspace::WorkspaceHost::mount(peers, &cfg.peer_id, source, &frame_iframe));
    // `x-fs`: the person's files, behind a grant the person makes in a picker
    // drawn over this stage (`crate::domain::apps::app_fs`).
    let fs_host = cfg
        .fs
        .clone()
        .and_then(|source| crate::shell::dom::app_fs::FsHost::mount(ctx, peers, &cfg.peer_id, source, &frame_iframe, &stage));
    let fs_for_listener = fs_host.clone();
    // `x-hand`: one app hands an item to the app the person picks (`B-250`).
    let hand_host = cfg
        .hand
        .clone()
        .and_then(|app| crate::shell::dom::app_hand::HandHost::mount(ctx, peers, &cfg.peer_id, app, &frame_iframe, &stage));
    let hand_for_listener = hand_host.clone();
    let files_declared = cfg.files;
    // Taken once, here, for the same reason `AppWindow::send_save` does: the
    // offer is a sequence of dispatched calls that must survive its first await.
    // `Err` carries the reason there is no route, in `file_offer`'s own words,
    // so the refusal a person reads is the same sentence File Transfer shows.
    let file_dispatch = peers
        .dispatch_handle(&cfg.peer_id)
        .ok_or_else(|| crate::domain::files::file_offer::not_routed_message(&cfg.peer_id));
    let file_status = file_ui.as_ref().map(|u| u.status.clone());
    let file_btn = file_ui.as_ref().map(|u| u.btn.clone());
    let file_save = file_ui.as_ref().map(|u| u.save.clone());
    let file_input = file_ui.as_ref().map(|u| u.input.clone());
    let app_label = cfg.game_id.clone();
    let window_id = ctx.window_id;
    // What an offer records as its origin (`file_offer::OfferSource`), so File
    // Transfer can say which app a file came from.
    let file_source = crate::domain::files::file_offer::OfferSource {
        set: cfg.set.clone(),
        app: cfg.game_id.clone(),
        name: cfg.game_name.clone(),
    };

    let writer = peers.dispatch_handle(&cfg.peer_id);
    let peer_id = cfg.peer_id.clone();
    let state_key = cfg.state_key.clone();
    let init_state = cfg.init_state.clone();

    // --- Save-state debounce + bounded-retention reclaim ---------------------
    // The running app posts `state` on every move. Rather than write each one
    // (the append-only content store would orphan a blob per move), we hold the
    // latest pending JSON and write it on a trailing-edge debounce; each write
    // records its content hash in a bounded ring and reclaims the blob that
    // falls out of the window (binding-safe). Teardown flushes any pending
    // write so the latest save is never lost.
    let save_path =
        crate::app_paths::app_save_path(crate::app_paths::APP_ID, &peer_id, &state_key);
    let ring = Rc::new(RefCell::new(SaveRing::seeded(DEFAULT_RETAIN, cfg.init_save_hash)));
    let pending: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let timer_id: Rc<Cell<Option<i32>>> = Rc::new(Cell::new(None));
    let timer_cb: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));

    // Persist the pending save now: put the latest value, then reclaim the
    // hash the retention ring evicted. No-op when nothing is pending.
    //
    // Each completed put bumps `window.__entity_app_save_seq`, the write-side
    // counterpart to the `data-app-state-seq` iframe stamp below. It lets a gate
    // assert that a save actually LANDED, rather than that a `state` message was
    // merely received — the two are a debounce apart, and the tear-down
    // regression this pins (`a_running_app_survives_its_own_save`) is triggered
    // by the write, not by the message. Without it that gate is satisfied by an
    // app that never saved.
    //
    // It is deliberately NOT an attribute on the iframe, where every other
    // host-side observable lives: the regression's whole signature is that the
    // iframe is REPLACED, so a stamp on it is destroyed at exactly the moment a
    // gate needs to read it back. A page-level counter outlives the rebuild, so
    // "the save landed" and "the app survived" stay independently observable.
    let flush: Rc<dyn Fn()> = {
        let pending = pending.clone();
        let ring = ring.clone();
        let writer = writer.clone();
        let save_path = save_path.clone();
        Rc::new(move || {
            let Some(json) = pending.borrow_mut().take() else {
                return;
            };
            let Some(writer) = writer.as_ref() else { return };
            let entity = AppSave::new(json).to_entity();
            let hash = entity.content_hash;
            let mut ring = ring.borrow_mut();
            if ring.is_head(&hash) {
                return; // identical to the last write — store already has it
            }
            // Counted once kept, not when sent: the write is dispatched and kept
            // before it is seen (`B-178` step 5), and the gates read this count
            // as *the save landed*.
            let (kept, path) = (writer.clone(), save_path.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match kept.put_wait(path, entity).await {
                    Ok(()) => note_save_written(),
                    Err(e) => tracing::warn!(error = %e, "app save: the write was refused"),
                }
            });
            if let Some(evicted) = ring.record(hash) {
                writer.content_remove_detached(evicted);
            }
        })
    };

    // (Re)arm the trailing-edge debounce: cancel any in-flight timer and start
    // a fresh one that flushes when the burst goes quiet.
    let schedule: Rc<dyn Fn()> = {
        let timer_id = timer_id.clone();
        let timer_cb = timer_cb.clone();
        let flush = flush.clone();
        Rc::new(move || {
            let Some(win) = web_sys::window() else { return };
            if let Some(id) = timer_id.take() {
                win.clear_timeout_with_handle(id);
            }
            let cb = Closure::wrap(Box::new({
                let timer_id = timer_id.clone();
                let flush = flush.clone();
                move || {
                    timer_id.set(None);
                    flush();
                }
            }) as Box<dyn FnMut()>);
            if let Ok(id) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                cb.as_ref().unchecked_ref(),
                SAVE_DEBOUNCE_MS,
            ) {
                timer_id.set(Some(id));
            }
            *timer_cb.borrow_mut() = Some(cb); // keep alive until it fires
        })
    };

    // D13 surface: count `state` messages received from the app and stamp the
    // running total on the iframe (`data-app-state-seq`). Cheap, program-blind,
    // and the only cross-boundary observable that an app running in a *sandboxed*
    // iframe (whose document we can't read) is emitting evolving state — the L5
    // app-host e2e reads it to prove the inner peer's tick loop advances.
    let state_seq = Rc::new(Cell::new(0u32));

    let closure = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let msg_event: MessageEvent = match e.dyn_into() {
            Ok(m) => m,
            Err(_) => return,
        };
        // Bind this host loop to ITS OWN iframe. The `message` listener is
        // attached to the global window, so with two app windows open at once
        // (Games + Apps both run an app), each host would otherwise receive the
        // other's `state` (→ cross-writes the wrong save path) and its
        // `ready-for-init` (→ spuriously re-inits the wrong iframe). Compare the
        // sending WindowProxy to our frame's contentWindow. When the source is
        // present and doesn't match, drop it; a missing source (non-window
        // sender) falls through to the field check below — no save-path regression.
        if let (Some(src), Some(cw)) = (msg_event.source(), frame_iframe.content_window()) {
            if !js_sys::Object::is(src.as_ref(), cw.as_ref()) {
                return;
            }
        }
        let data = msg_event.data();
        // Ignore anything that isn't from an entity-app (other scripts post too).
        let source = js_sys::Reflect::get(&data, &JsValue::from_str("source"))
            .ok()
            .and_then(|v| v.as_string());
        if source.as_deref() != Some("entity-app") {
            return;
        }
        let mtype = js_sys::Reflect::get(&data, &JsValue::from_str("type"))
            .ok()
            .and_then(|v| v.as_string());

        match mtype.as_deref() {
            Some("ready-for-init") => {
                // ⭐ The whole init, held by the hand host until the releases
                // of the launcher's not-yet-held apps are in (`B-269`): an app
                // reads `hands[].to` from init once, and the contract has no
                // message that updates it.
                let frame_iframe = frame_iframe.clone();
                let init_state = init_state.clone();
                let asset_host = asset_host.clone();
                let workspace_host = workspace_host.clone();
                let fs_host = fs_host.clone();
                let hand_wait = hand_host.clone();
                let hand_host = hand_host.clone();
                let viewport_last = viewport_last.clone();
                let inited = inited.clone();
                let send_init = move || {
                let content = match frame_iframe.content_window() {
                    Some(w) => w,
                    None => return,
                };
                let out = js_sys::Object::new();
                let _ = js_sys::Reflect::set(
                    &out,
                    &JsValue::from_str("source"),
                    &JsValue::from_str("entity-host"),
                );
                let _ = js_sys::Reflect::set(
                    &out,
                    &JsValue::from_str("type"),
                    &JsValue::from_str("init"),
                );
                // saved object (parse the stored JSON) or null for a fresh start.
                let state_val = if init_state.is_empty() {
                    JsValue::NULL
                } else {
                    js_sys::JSON::parse(&init_state).unwrap_or(JsValue::NULL)
                };
                let _ = js_sys::Reflect::set(&out, &JsValue::from_str("state"), &state_val);
                // i18n P2: hand the app the host locale + direction so it can
                // localize itself. The sandboxed iframe is a SEPARATE document —
                // our `<html lang/dir>` doesn't cross into it — so the app reads
                // these and applies them to its own root. `locale` is a BCP-47
                // id (`en`, `en-XA`, …); `dir` is `ltr`/`rtl`. A locale switch
                // re-inits the iframe (mark_all_dirty rebuild → fresh
                // ready-for-init) with the new values, state restored from the
                // app's own save. Contract: REFERENCE-ENTITY-JS-APPS-PLATFORM §2.
                let locale = crate::i18n::active_id();
                let dir = crate::i18n::resolve(locale).dir;
                let _ = js_sys::Reflect::set(
                    &out,
                    &JsValue::from_str("locale"),
                    &JsValue::from_str(locale),
                );
                let _ = js_sys::Reflect::set(&out, &JsValue::from_str("dir"), &JsValue::from_str(dir));
                // Light or dark: the app cannot see our theme (`entity-apps` EMBEDDING §2), and a
                // `scheme` message follows each change (`post_scheme`).
                let scheme = crate::base::theme_tokens::current_scheme();
                let _ = js_sys::Reflect::set(&out, &JsValue::from_str("scheme"), &JsValue::from_str(scheme));
                let _ = frame_iframe.set_attribute("data-host-scheme", scheme);
                // The bundles this host answers `x-asset-get` for, so the app can
                // choose host mode before its first request rather than timing
                // one out. Only for an app that declared some.
                if let Some(assets) = &asset_host {
                    let names = js_sys::Array::new();
                    for n in assets.bundle_names() {
                        names.push(&JsValue::from_str(&n));
                    }
                    let _ = js_sys::Reflect::set(
                        &out,
                        &JsValue::from_str(crate::domain::apps::assets::INIT_KEY),
                        &names,
                    );
                }
                // The workspace, only for an app that declared one: `true` when
                // a save could land, `false` when this store cannot hold one.
                if let Some(ws) = &workspace_host {
                    let _ = js_sys::Reflect::set(
                        &out,
                        &JsValue::from_str(crate::domain::apps::workspace::INIT_KEY),
                        &JsValue::from_bool(ws.usable()),
                    );
                }
                // The file verbs, only for an app that declared them. THIS ARM WAS
                // MISSING until 2026-09-16 while the verbs themselves shipped on
                // 09-14, so entity-apps' `ext.files.available()` — which reads this
                // offer, `=== true` — could only ever answer false against us. An
                // app would then either draw no file affordance or ask and wait for
                // a host it had been given no way to recognise. Their EMBEDDING §8:
                // "a host that implements the verbs and says nothing leaves an app
                // unable to tell it from a host that will never answer."
                if files_declared {
                    let _ = js_sys::Reflect::set(
                        &out,
                        &JsValue::from_str(crate::domain::apps::app_files::INIT_KEY),
                        &JsValue::from_bool(true),
                    );
                }
                // `x-fs`: an OBJECT (HOST-FILES §1 — `true` reads as absent).
                // Absent when not hosted here, so the app uses the device.
                if let Some(fs) = &fs_host {
                    let _ = js_sys::Reflect::set(&out, &JsValue::from_str(crate::domain::apps::app_fs::INIT_KEY), &fs.offer());
                }
                // `x-hand`: the offer, and what waits for this app (`B-250`).
                if let Some(hand) = &hand_host {
                    let _ = js_sys::Reflect::set(&out, &JsValue::from_str(crate::domain::apps::app_hand::INIT_KEY), &hand.offer());
                }
                let _ = content.post_message(&out, "*");
                // Record what locale we initialized this app with — a debug
                // affordance + the e2e's observable that the host delivered it.
                let _ = frame_iframe.set_attribute("data-host-locale", locale);

                // Honor the host contract: forward the frame's viewport + safe-area
                // insets (the app's env() reads 0 inside the sandbox). The game's
                // canvas sizes itself via ResizeObserver; this is for the control
                // bar's safe-area padding. The iframe is interior to our chrome, so
                // device insets are 0 (our window/status-bar owns the screen edge).
                // ⭐ And again on every size change from here on (their F-4,
                // EMBEDDING §4: *"after init, and on resize/rotation"*) — the
                // frame observer below posts it once `inited` is set.
                viewport_last.set(None);
                inited.set(true);
                post_viewport(&frame_iframe, &viewport_last);
                };
                match hand_wait {
                    Some(hand) => hand.when_settled(Box::new(send_init)),
                    None => send_init(),
                }
            }
            Some("state") => {
                // "Persist this." Treat the state as opaque: stringify and hold
                // it as the pending save; the trailing-edge debounce writes the
                // latest value (and reclaims superseded blobs) when play pauses.
                let Ok(state) = js_sys::Reflect::get(&data, &JsValue::from_str("state")) else {
                    return;
                };
                let Ok(json) = js_sys::JSON::stringify(&state) else {
                    return;
                };
                if let Some(s) = json.as_string() {
                    // D13: bump + stamp the received-state counter (see state_seq).
                    let seq = state_seq.get().wrapping_add(1);
                    state_seq.set(seq);
                    let _ = frame_iframe.set_attribute("data-app-state-seq", &seq.to_string());
                    *pending.borrow_mut() = Some(s);
                    schedule();
                }
            }
            // The app's own account of its load — a local extension, read only
            // while a System Monitor is open (the sampler drops it otherwise).
            // The app's screen, so the window can be sized to show all of it.
            Some(crate::shell::windowing::window_size::MSG_VIEW) => {
                let num = |k: &str| js_sys::Reflect::get(&data, &JsValue::from_str(k)).ok().and_then(|v| v.as_f64());
                let view = match (num("screen_w"), num("screen_h")) {
                    (Some(w), Some(h)) => {
                        crate::shell::windowing::window_size::AppView::new(w, h, num("extra_w").unwrap_or(0.0), num("extra_h").unwrap_or(0.0))
                    }
                    _ => None,
                };
                match view {
                    Some(v) => {
                        if app_view.get() != Some(v) {
                            app_view.set(Some(v));
                            let _ = fit_btn.remove_attribute("hidden");
                            refit();
                        }
                    }
                    None => tracing::warn!(app = %app_label, "app view: x-view that describes no screen — ignored"),
                }
            }
            Some(crate::shell::monitor::MSG_STATS) => {
                let num = |k: &str| js_sys::Reflect::get(&data, &JsValue::from_str(k)).ok().and_then(|v| v.as_f64());
                if let (Some(busy), Some(span)) = (num("busy_ms"), num("span_ms")) {
                    crate::shell::monitor::sampler::note_app_stats(window_id, busy, span, num("instructions"), num("memory_bytes"));
                }
            }
            Some(crate::domain::apps::assets::MSG_GET) => match &asset_host {
                Some(assets) => assets.handle_get(&data),
                // Not declared: dropped without a reply, the `x-files` rule —
                // the app never asked to receive one.
                None => tracing::warn!(
                    app = %app_label,
                    "app asset: x-asset-get from an app that declares no asset bundles — ignored"
                ),
            },
            Some(
                t @ (crate::domain::apps::workspace::MSG_LIST
                | crate::domain::apps::workspace::MSG_GET
                | crate::domain::apps::workspace::MSG_SAVE),
            ) => match &workspace_host {
                Some(ws) => ws.handle(t, &data),
                // Not declared: dropped without a reply, the `x-files` rule.
                None => tracing::warn!(
                    app = %app_label,
                    kind = %t,
                    "app workspace: request from an app that declares no workspace — ignored"
                ),
            },
            Some(t) if crate::shell::dom::app_hand::HandHost::handles(t) => match &hand_host {
                Some(hand) => hand.handle(t, &data),
                // Not offered: dropped without a reply, the `x-files` rule.
                None => tracing::warn!(app = %app_label, kind = %t, "app hand: a message from an app this host offers no hand to — ignored"),
            },
            Some(t) if t.starts_with("x-fs-") => match &fs_host {
                Some(fs) => fs.handle(t, &data),
                // Not offered: dropped without a reply, the `x-files` rule.
                None => tracing::warn!(app = %app_label, kind = %t, "app fs: request from an app this host offers no files to — ignored"),
            },
            Some(crate::domain::apps::app_files::MSG_FILE) => {
                receive_file(
                    &data,
                    files_declared,
                    &file_source,
                    &frame_iframe,
                    file_dispatch.clone(),
                    file_status.clone(),
                    file_save.clone(),
                );
            }
            Some(crate::domain::apps::app_files::MSG_REQUEST_FILE) => {
                if !files_declared {
                    tracing::warn!(
                        app = %app_label,
                        "app file: x-request-file from an app that does not declare x-files — ignored"
                    );
                    return;
                }
                let accept = js_sys::Reflect::get(&data, &JsValue::from_str("accept"))
                    .ok()
                    .and_then(|v| v.as_string())
                    .filter(|a| a.len() <= 256);
                let _ = frame_iframe.set_attribute("data-app-file-requested", "1");
                // ⭐ `B-242`: an app we also offer `x-fs` gets the person's files
                // over it, with *From this device…* inside — not a lit button to
                // go and find.
                if let Some(fs) = &fs_host {
                    fs.start_handoff(accept.as_deref(), file_input.clone());
                    return;
                }
                // Raise the control; the person's tap is the gesture a chooser needs.
                if let Some(btn) = &file_btn {
                    let _ = btn.class_list().add_1("gm-file-requested"); // i18n-ignore — CSS class name
                }
                if let Some(input) = &file_input {
                    // `accept` narrows the chooser. Only a short string: it is a
                    // hint from a sandboxed page, and the attribute is ours.
                    match &accept {
                        Some(accept) => util::set_attr(input, "accept", accept),
                        None => {
                            let _ = input.remove_attribute("accept");
                        }
                    }
                }
                if let Some(status) = &file_status {
                    util::set_text(status, &crate::i18n::t("apps.file.requested", &[]));
                }
            }
            _ => {}
        }
    }) as Box<dyn FnMut(web_sys::Event)>);

    if let Some(win) = web_sys::window() {
        let _ =
            win.add_event_listener_with_callback("message", closure.as_ref().unchecked_ref());
    }
    Some(HostListener {
        message: closure,
        timer_id,
        _timer_cb: timer_cb,
        flush,
        resize,
        fs: fs_for_listener,
        hand: hand_for_listener,
        identity: identity.to_string(),
        wrapper: wrapper_for_listener,
        closures: session,
    })
}

/// The player's file controls, present only for an app that declared `x-files`.
struct FileUi {
    input: Element,
    btn: Element,
    status: Element,
    /// "Download" for the most recently kept file; hidden until one is.
    save: Element,
}

/// Host → app: the "send a file" button opens a chooser and posts the chosen
/// file into the frame as [`crate::domain::apps::app_files::MSG_FILE`].
fn wire_file_picker(
    ctx: &DomCtx,
    ui: &FileUi,
    frame: &web_sys::HtmlIFrameElement,
    dispatch: Result<crate::adapters::entity::dispatch_handle::DispatchHandle, String>,
) {
    // "Download": read the kept file back out of our own store and
    // hand it to the browser. The tap is the gesture; the read is local.
    {
        let save = ui.save.clone();
        let status = ui.status.clone();
        ctx.listen(&ui.save, "click", move |_| {
            let (Some(folder), Some(blob), Some(name)) = (
                save.get_attribute("data-file-folder"),
                save.get_attribute("data-file-blob"),
                save.get_attribute("data-file-name"),
            ) else {
                return;
            };
            let status = status.clone();
            let fail_name = name.clone();
            let failed = move |why: String| {
                tracing::warn!(name = %fail_name, error = %why, "app file: save to device failed");
                util::set_text(
                    &status,
                    &crate::i18n::t("filetransfer.save_failed", &[("name", &fail_name), ("why", &why)]),
                );
            };
            let dispatch = match dispatch.clone() {
                Ok(d) => d,
                Err(why) => return failed(why),
            };
            let blob = match crate::domain::files::file_offer::hash_from_id(&blob) {
                Ok(h) => h,
                Err(e) => return failed(e),
            };
            wasm_bindgen_futures::spawn_local(async move {
                let saved = match crate::domain::files::person_files::read_blob(&dispatch, &folder, &blob).await {
                    Ok(bytes) => crate::adapters::entity::ops::download::save_bytes(&name, &bytes).map(|()| bytes.len()),
                    Err(e) => Err(e),
                };
                match saved {
                    Ok(n) => tracing::info!(name = %name, bytes = n, "app file: saved to this device"),
                    Err(why) => failed(why),
                }
            });
        });
    }
    {
        let input = ui.input.clone();
        let status = ui.status.clone();
        ctx.listen(&ui.btn, "click", move |_| {
            let Ok(el) = input.clone().dyn_into::<web_sys::HtmlElement>() else { return };
            // `show_file_picker` REPORTS a refused chooser — a bare `.click()`
            // was a silent dead button on Android (see `file_transfer`).
            if let Err(why) = util::show_file_picker(&el) {
                util::set_text(&status, &crate::i18n::t("apps.file.not_sent", &[("why", &why)]));
            }
        });
    }
    let input = ui.input.clone();
    let btn = ui.btn.clone();
    let status = ui.status.clone();
    let frame = frame.clone();
    ctx.listen(&ui.input, "change", move |_| {
        let Ok(inp) = input.clone().dyn_into::<web_sys::HtmlInputElement>() else { return };
        let Some(file) = inp.files().and_then(|f| f.get(0)) else { return };
        // Clear it, or choosing the same file twice fires no second `change`.
        inp.set_value("");
        let _ = btn.class_list().remove_1("gm-file-requested"); // i18n-ignore — CSS class name
        let name = file.name();
        let size = file.size() as u64;
        // One limit in both directions: the app holds what it is sent in memory
        // exactly as the host holds what it keeps.
        if size > crate::base::bytes::MAX_OFFER_BYTES {
            let why = crate::domain::files::file_offer::too_large_message(&name, size);
            util::set_text(&status, &crate::i18n::t("apps.file.not_sent", &[("why", &why)]));
            return;
        }
        let media_type = file.type_();
        let status = status.clone();
        let frame = frame.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let buf = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(b) => b,
                Err(e) => {
                    let why = format!("{e:?}");
                    util::set_text(&status, &crate::i18n::t("apps.file.not_sent", &[("why", &why)]));
                    return;
                }
            };
            let Some(cw) = frame.content_window() else { return };
            let msg = host_message(crate::domain::apps::app_files::MSG_FILE);
            let _ = js_sys::Reflect::set(&msg, &JsValue::from_str("name"), &JsValue::from_str(&name));
            let _ = js_sys::Reflect::set(
                &msg,
                &JsValue::from_str("media_type"),
                &JsValue::from_str(&media_type),
            );
            let _ = js_sys::Reflect::set(&msg, &JsValue::from_str("data"), &buf);
            match cw.post_message(&msg, "*") {
                Ok(()) => {
                    util::set_text(&status, &crate::i18n::t("apps.file.sent", &[("name", &name)]));
                    let seq = frame
                        .get_attribute("data-app-file-sent-seq")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0)
                        .wrapping_add(1);
                    let _ = frame.set_attribute("data-app-file-sent-seq", &seq.to_string());
                }
                Err(e) => {
                    let why = format!("{e:?}");
                    util::set_text(&status, &crate::i18n::t("apps.file.not_sent", &[("why", &why)]));
                }
            }
        });
    });
}

/// `{source: 'entity-host', type}` — the envelope every host message carries.
fn host_message(mtype: &str) -> js_sys::Object {
    let out = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&out, &JsValue::from_str("source"), &JsValue::from_str("entity-host"));
    let _ = js_sys::Reflect::set(&out, &JsValue::from_str("type"), &JsValue::from_str(mtype));
    out
}

/// The bytes of an `ArrayBuffer` or any `ArrayBufferView`, as a `Uint8Array`
/// over exactly those bytes. **Byte offset and length, never `.buffer`**: a
/// view can be a window into a larger buffer, and reading the whole buffer is
/// the trailing-garbage bug the run-environment measured on this same channel.
fn file_bytes(v: &JsValue) -> Option<js_sys::Uint8Array> {
    if v.is_instance_of::<js_sys::ArrayBuffer>() {
        return Some(js_sys::Uint8Array::new(v));
    }
    if js_sys::ArrayBuffer::is_view(v) {
        let num = |k: &str| js_sys::Reflect::get(v, &JsValue::from_str(k)).ok()?.as_f64();
        let buffer = js_sys::Reflect::get(v, &JsValue::from_str("buffer")).ok()?;
        let off = num("byteOffset")? as u32;
        let len = num("byteLength")? as u32;
        return Some(js_sys::Uint8Array::new_with_byte_offset_and_length(&buffer, off, len));
    }
    None
}

/// [`file_bytes`], for the other app-boundary hosts in `dom`.
pub(crate) fn bytes_of(v: &JsValue) -> Option<js_sys::Uint8Array> {
    file_bytes(v)
}

/// App → host: decide on an `x-file`, put it in the PERSON'S files
/// (`crate::domain::files::app_output` — never as an offer: a file pulled out
/// of an app is not shared), and ALWAYS answer a declared app with
/// `x-file-result`. See [`crate::domain::apps::app_files`].
fn receive_file(
    data: &JsValue,
    declared: bool,
    source: &crate::domain::files::file_offer::OfferSource,
    frame: &web_sys::HtmlIFrameElement,
    dispatch: Result<crate::adapters::entity::dispatch_handle::DispatchHandle, String>,
    status: Option<Element>,
    save: Option<Element>,
) {
    let name = js_sys::Reflect::get(data, &JsValue::from_str("name")).ok().and_then(|v| v.as_string());
    let bytes = js_sys::Reflect::get(data, &JsValue::from_str("data")).ok().and_then(|v| file_bytes(&v));
    // Declared by the app, the file's writer — so it may be recorded (`FileRecord::media_type`).
    let media_type = js_sys::Reflect::get(data, &JsValue::from_str("media_type"))
        .ok()
        .and_then(|v| v.as_string())
        .filter(|m| !m.is_empty() && m.len() <= 255);
    let size = bytes.as_ref().map(|b| b.length() as u64);
    let app = source.app.as_str();

    let kept_name = match crate::domain::apps::app_files::admit(declared, name.as_deref(), size) {
        Ok(n) => n,
        Err(crate::domain::apps::app_files::Refusal::NotDeclared) => {
            // No reply: the app never asked to receive one (app_files module doc).
            tracing::warn!(app = %app, "app file: x-file from an app that does not declare x-files — dropped");
            return;
        }
        Err(refusal) => {
            file_result(frame, status.as_ref(), None, app, name.as_deref().unwrap_or(""), Err(refusal));
            return;
        }
    };
    // Admitted, so `size` fit the limit: now, and only now, copy the bytes out.
    let Some(bytes) = bytes else { return };
    let raw = bytes.to_vec();
    let dispatch = match dispatch {
        Ok(d) => d,
        Err(why) => {
            file_result(frame, status.as_ref(), None, app, &kept_name, Err(crate::domain::apps::app_files::Refusal::StoreFailed(why)));
            return;
        }
    };
    let frame = frame.clone();
    let source = source.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let app = source.app.clone();
        let root = crate::i18n::t("files.place_hub", &[]);
        let dir = crate::i18n::t("files.app_output", &[]);
        let app_name = if source.name.is_empty() { &source.app } else { &source.name };
        let outcome = crate::domain::files::app_output::place(
            &dispatch,
            &root,
            &dir,
            app_name,
            &kept_name,
            &raw,
            media_type,
            js_sys::Date::now() as u64,
        )
        .await
        .map(|placed| Landed { root, placed })
        .map_err(crate::domain::apps::app_files::Refusal::StoreFailed);
        file_result(&frame, status.as_ref(), save.as_ref(), &app, &kept_name, outcome);
    });
}

/// Where an app's file landed, for the reply and the player bar.
struct Landed {
    /// The root folder's label, as the person sees it.
    root: String,
    placed: crate::domain::files::app_output::Placed,
}

impl Landed {
    /// `Files › App output › Doc Converter` — the folder, as a path a person follows.
    fn place(&self) -> String {
        let dir = self.placed.rel.rsplit_once('/').map_or("", |(d, _)| d);
        std::iter::once(self.root.as_str()).chain(dir.split('/')).collect::<Vec<_>>().join(" \u{203A} ") // i18n-ignore — a separator glyph
    }

    fn file_name(&self) -> &str {
        self.placed.rel.rsplit_once('/').map_or(self.placed.rel.as_str(), |(_, n)| n)
    }
}

/// Report a file's fate in all three places it has to be visible: the app (the
/// wire reply it branches on), the person (the status line), and a gate (the
/// frame's `data-app-file-*` stamps plus one log line).
fn file_result(
    frame: &web_sys::HtmlIFrameElement,
    status: Option<&Element>,
    save: Option<&Element>,
    app: &str,
    name: &str,
    outcome: Result<Landed, crate::domain::apps::app_files::Refusal>,
) {
    let msg = host_message(crate::domain::apps::app_files::MSG_FILE_RESULT);
    let _ = js_sys::Reflect::set(&msg, &JsValue::from_str("name"), &JsValue::from_str(name));
    let _ = js_sys::Reflect::set(&msg, &JsValue::from_str("ok"), &JsValue::from_bool(outcome.is_ok()));
    // `detail` is the sentence the person reads in the player bar, handed to
    // the app too: an app with its own screen (a terminal) can only tell the
    // person where the file went if the host says so. Prose, never branched on.
    let (code, detail) = match &outcome {
        Ok(landed) => {
            let place = landed.place();
            let file = landed.file_name();
            tracing::info!(app = %app, name = %name, folder = %landed.placed.folder, rel = %landed.placed.rel, "app file: placed in the person's files");
            // Point the save button at this file and show it. A refusal leaves
            // it naming the previous file, which is still a real file.
            if let Some(b) = save {
                let _ = b.set_attribute("data-file-folder", &landed.placed.folder);
                let _ = b.set_attribute("data-file-blob", &landed.placed.record.content.to_hex());
                let _ = b.set_attribute("data-file-name", file);
                let _ = b.remove_attribute("hidden");
            }
            ("kept", crate::i18n::t("apps.file.placed", &[("name", file), ("place", &place)]))
        }
        Err(refusal) => {
            let _ = js_sys::Reflect::set(&msg, &JsValue::from_str("reason"), &JsValue::from_str(refusal.code()));
            tracing::warn!(app = %app, name = %name, reason = refusal.code(), detail = %refusal.describe(), "app file: refused");
            (
                refusal.code(),
                crate::i18n::t("apps.file.refused", &[("name", name), ("why", &refusal.describe())]),
            )
        }
    };
    if let Some(s) = status {
        util::set_text(s, &detail);
    }
    let _ = js_sys::Reflect::set(&msg, &JsValue::from_str("detail"), &JsValue::from_str(&detail));
    let _ = frame.set_attribute("data-app-file-last", code);
    if code == "kept" {
        let seq = frame
            .get_attribute("data-app-file-seq")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
            .wrapping_add(1);
        let _ = frame.set_attribute("data-app-file-seq", &seq.to_string());
    }
    if let Some(cw) = frame.content_window() {
        let _ = cw.post_message(&msg, "*");
    }
}

/// Tell the app its frame's size (`viewport`, EMBEDDING §4), when it changed
/// since the last one sent. Safe-area insets are 0: the frame is interior to
/// our chrome, which owns the screen's edges.
/// `{type:'scheme', scheme}` to the app, when the app theme changed (`entity-apps` EMBEDDING §2). Stamped on
/// the frame as what the host last said, the e2e's observable.
fn post_scheme(frame: &web_sys::HtmlIFrameElement) {
    let Some(content) = frame.content_window() else { return };
    let scheme = crate::base::theme_tokens::current_scheme();
    if frame.get_attribute("data-host-scheme").as_deref() == Some(scheme) {
        return;
    }
    let out = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&out, &JsValue::from_str("source"), &JsValue::from_str("entity-host"));
    let _ = js_sys::Reflect::set(&out, &JsValue::from_str("type"), &JsValue::from_str("scheme"));
    let _ = js_sys::Reflect::set(&out, &JsValue::from_str("scheme"), &JsValue::from_str(scheme));
    let _ = content.post_message(&out, "*");
    let _ = frame.set_attribute("data-host-scheme", scheme);
}

fn post_viewport(frame: &web_sys::HtmlIFrameElement, last: &Cell<Option<(i32, i32)>>) {
    let size = (frame.client_width(), frame.client_height());
    if size.0 <= 0 || last.get() == Some(size) {
        return;
    }
    let Some(content) = frame.content_window() else { return };
    last.set(Some(size));
    let vp = host_message("viewport");
    let _ = js_sys::Reflect::set(&vp, &JsValue::from_str("width"), &JsValue::from_f64(size.0 as f64));
    let _ = js_sys::Reflect::set(&vp, &JsValue::from_str("height"), &JsValue::from_f64(size.1 as f64));
    let safe = js_sys::Object::new();
    for side in ["top", "right", "bottom", "left"] {
        let _ = js_sys::Reflect::set(&safe, &JsValue::from_str(side), &JsValue::from_f64(0.0));
    }
    let _ = js_sys::Reflect::set(&vp, &JsValue::from_str("safe"), &safe);
    let _ = content.post_message(&vp, "*");
    let _ = frame.set_attribute("data-app-viewports", &frame.get_attribute("data-app-viewports").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).wrapping_add(1).to_string());
}

/// Remove a previously-installed host loop (called on window drop / before
/// reinstalling) so listeners don't accumulate. **Flushes any pending save**
/// and cancels the debounce timer first, so the latest save is persisted on
/// every teardown (back-to-grid, rebuild, window close) — never silently lost.
pub fn remove_listener(listener: &HostListener) {
    if let Some(win) = web_sys::window() {
        let _ = win.remove_event_listener_with_callback(
            "message",
            listener.message.as_ref().unchecked_ref(),
        );
        if let Some(id) = listener.timer_id.take() {
            win.clear_timeout_with_handle(id);
        }
    }
    if let Some((observer, _)) = &listener.resize {
        observer.disconnect();
    }
    if let Some(hand) = &listener.hand {
        hand.close();
    }
    (listener.flush)();
    // Each comes off its element as it drops (`util::Listener`).
    listener.closures.borrow_mut().clear();
}
