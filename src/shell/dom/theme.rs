//! Shared inline style constants for DOM window views.
//!
//! These are applied via set_attribute("style", ...) on individual elements.
//! The Shadow DOM stylesheet (style.rs) handles class-based layout; these
//! handle widget-level styling that's shared across window views.

// --- Spacing scale (REFERENCE-UI-DESIGN S1) ---------------------------------
// One constrained scale, base 4px. Use these instead of ad-hoc pixel values so
// spacing is consistent across windows. Rule of thumb: tight WITHIN a group
// (SP_1/SP_2), loose BETWEEN groups (SP_3/SP_4).
pub const SP_1: &str = "4px";
pub const SP_2: &str = "8px";
pub const SP_3: &str = "12px";
// The larger steps are the published scale (`REFERENCE-UI-DESIGN.md` S1,
// `SP_1..SP_6`), and a window migrating off ad-hoc pixels takes them from here.
#[allow(dead_code)] // the documented scale (S1); no window has migrated onto this step yet
pub const SP_4: &str = "16px";
#[allow(dead_code)] // the documented scale (S1); no window has migrated onto this step yet
pub const SP_5: &str = "24px";
#[allow(dead_code)] // the documented scale (S1); no window has migrated onto this step yet
pub const SP_6: &str = "32px";

/// Window section padding wrapper.
pub const SECTION: &str = "padding:12px";

/// Section heading (h2).
pub const HEADING: &str = "margin:0 0 8px";

/// Form label.
pub const LABEL: &str = "font-size:12px;font-weight:bold;display:block;margin-top:6px";

/// Radio/checkbox label (settings-style).
pub const LABEL_CHOICE: &str = "display:block;margin:4px 0;cursor:pointer";

/// Hint text below a form field.
pub const HINT: &str = "font-size:11px;color:var(--text-dim,#888);margin:0 0 4px 0";

/// Hint text belonging to **one choice in a group** — the line under a radio
/// row saying what that option is.
///
/// Same type as [`HINT`] with one difference, and it is the whole point: the
/// inline-start indent clears the radio and its label text, so the sentence
/// reads as *this option's* description rather than as a hint about the group.
/// Without it, five descriptions in a row and the group's own hint are six
/// paragraphs at the same indent, and which one belongs to which is a guess.
pub const OPTION_HINT: &str =
    "font-size:11px;color:var(--text-dim,#888);margin:0 0 6px 0;padding-inline-start:20px";

/// Row holding a full identifier plus its Copy button (Peer Connections' bound
/// peer id). Wraps rather than overflowing — a Base58 peer id is long, and the
/// point of showing it in full is that all of it is readable and selectable.
/// Spacing values are the SP_2/SP_3 steps, inlined because a `const` can't
/// interpolate them.
pub const ID_ROW: &str = "display:flex;align-items:center;gap:8px;margin:0 0 12px 0;flex-wrap:wrap";

/// The identifier itself inside [`ID_ROW`]: dim, monospace-sized, breakable at
/// any character, and `user-select:all` so one click selects the whole id (the
/// thing people actually want to do with it).
pub const ID_CODE: &str =
    "font-size:11px;color:var(--text-dim,#888);word-break:break-all;user-select:all";

/// Text input field.
pub const INPUT: &str = "display:block;width:100%;background:var(--input-bg,#0e0e1e);\
    color:var(--text,#e0e0e0);border:1px solid var(--border-strong,#444);padding:4px 8px;\
    font-family:var(--font-mono,monospace);font-size:12px;\
    border-radius:3px;box-sizing:border-box;margin:2px 0 6px 0";

/// Multi-line text area (markdown/content editors). Pair with
/// `util::tracked_textarea` so typing survives rebuilds.
/// Native color-picker swatch (`<input type=color>`) — compact square sized
/// to sit beside a text input in a token-editor row.
pub const COLOR_SWATCH: &str = "width:28px;height:24px;padding:0;\
    border:1px solid var(--border-strong,#444);border-radius:3px;\
    background:var(--input-bg,#0e0e1e);cursor:pointer;flex:0 0 auto";

pub const TEXTAREA: &str = "display:block;width:100%;min-height:300px;\
    background:var(--input-bg,#0e0e1e);color:var(--text,#e0e0e0);\
    border:1px solid var(--border-strong,#444);padding:8px;font-size:13px;\
    font-family:var(--font-mono,monospace);line-height:1.5;border-radius:3px;\
    box-sizing:border-box;margin:2px 0 0 0;resize:vertical";

/// ⭐ **A short multi-line composer** — a post box, not a document editor.
///
/// [`TEXTAREA`] is `min-height:300px` because its callers are editors (the
/// Knowledge Base body, the site editor). A feed post was a **single-line
/// `INPUT`** stretched across the whole window, which is wrong twice: the body
/// is markdown, so it has line breaks, and a 1400-pixel-wide one-line box is
/// the widest possible way to show the least possible text.
///
/// `max-width` is [`READING_COLUMN`]'s number for the same reason — what you
/// type and what other people then read are the same measure.
pub const COMPOSE_BOX: &str = "display:block;width:100%;max-width:720px;min-height:78px;\
    background:var(--input-bg,#0e0e1e);color:var(--text,#e0e0e0);\
    border:1px solid var(--border-strong,#444);padding:8px;font-size:13px;\
    line-height:1.5;border-radius:3px;box-sizing:border-box;margin:2px 0 6px 0;\
    resize:vertical";

/// ⭐ **A reading column.** Prose at the full width of a maximized window is
/// unreadable — the eye loses the line on the way back. 720px is not a new
/// number: it is what the Site Browser's own document column already uses
/// (`dom::content_site`), so a post and a page measure the same.
///
/// Applied to the parts a person *reads*, never to the tables — a browse row
/// has columns and wants the width it is given.
pub const READING_COLUMN: &str = "max-width:720px";

/// Select dropdown.
pub const SELECT: &str = "display:block;width:100%;background:var(--input-bg,#0e0e1e);\
    color:var(--text,#e0e0e0);border:1px solid var(--border-strong,#444);padding:4px 8px;\
    font-size:12px;border-radius:3px;box-sizing:border-box;margin:2px 0 6px 0";
/// [`SELECT`] sized to its options, for a choice that sits in a row beside
/// other things (a person's role on their row) rather than filling a form line.
pub const SELECT_INLINE: &str = "display:inline-block;width:auto;background:var(--input-bg,#0e0e1e);\
    color:var(--text,#e0e0e0);border:1px solid var(--border-strong,#444);padding:2px 6px;\
    font-size:12px;border-radius:3px;box-sizing:border-box;margin:0";

/// Primary action button (green).
pub const BTN_PRIMARY: &str = "background:var(--btn-primary-bg,#2a4a2e);\
    color:var(--accent-green,#c0e0c0);border:1px solid var(--btn-primary-border,#4a4);\
    padding:6px 16px;border-radius:3px;cursor:pointer;font-size:13px;margin:2px";

/// Secondary action button (blue).
pub const BTN_SECONDARY: &str = "background:var(--surface,#2a2a4e);\
    color:var(--accent-2,#c0c0e0);border:1px solid var(--btn-secondary-border,#66f);\
    padding:6px 16px;border-radius:3px;cursor:pointer;font-size:13px;margin:2px";

/// Small/neutral button.
pub const BTN_SMALL: &str = "background:var(--surface,#2a2a4e);color:var(--text-muted,#c0c0c0);\
    border:1px solid var(--border-strong,#444);\
    padding:4px 12px;border-radius:3px;cursor:pointer";
/// [`BTN_SMALL`] marked as the place the person is in (`ButtonKind::SmallCurrent`): the accent border, full text.
pub const BTN_SMALL_CURRENT: &str = "background:var(--surface,#2a2a4e);color:var(--text,#e2e2ea);\
    border:1px solid var(--accent,#7c6cf0);\
    padding:4px 12px;border-radius:3px;cursor:pointer";

/// Destructive action button (Delete/Forget) — outlined in the error color,
/// never solid: a destructive action is never styled as the group's primary
/// (S3). Promoted from Site Editor's local `BTN_DANGER`, metrics harmonized
/// with the `BTN_*` family.
pub const BTN_DESTRUCTIVE: &str = "background:transparent;color:var(--status-err,#f66);\
    border:1px solid var(--status-err,#f66);\
    padding:6px 16px;border-radius:3px;cursor:pointer;font-size:13px;margin:2px";

/// Toggle button (active state).
pub const TOGGLE_ACTIVE: &str = "background:var(--surface,#2a2a4e);color:var(--text-muted,#c0c0c0);\
    border:1px solid var(--btn-secondary-border,#66f);\
    padding:4px 12px;border-radius:3px;cursor:pointer;font-size:12px";

/// Toggle button (inactive state).
pub const TOGGLE_INACTIVE: &str = "background:var(--bg,#1a1a2e);color:var(--text-dim,#888);\
    border:1px solid var(--border-strong,#444);\
    padding:4px 12px;border-radius:3px;cursor:pointer;font-size:12px";

/// Collapsible section header (the shared disclosure primitive —
/// `components::collapsible_header`). A full-width, left-aligned toggle button
/// carrying a ▾/▸ marker + label. One look for every "New/section" disclosure,
/// so Peers, Site Creator, etc. can't drift into bespoke reveals.
pub const COLLAPSIBLE_HEADER: &str = "display:flex;align-items:center;gap:8px;width:100%;\
    text-align:start;background:var(--surface-sunken,#15152a);color:var(--text,#e0e0e0);\
    border:1px solid var(--border,#2a2a4e);border-radius:6px;padding:9px 12px;margin-top:12px;\
    font-size:15px;font-weight:bold;cursor:pointer";

/// Pre-formatted output area (event log, results).
pub const PRE_OUTPUT: &str = "background:var(--surface-sunken,#0a0a1a);padding:8px;border-radius:4px;\
    font-size:11px;max-height:400px;overflow:auto;white-space:pre-wrap;margin:0";

/// ⭐ The conflict compare panel (`B-136`): monospace lines, scrolled, sunken.
pub const DIFF_PANEL: &str = "background:var(--surface-sunken,#0a0a1a);padding:8px;border-radius:4px;\
    font-family:var(--font-mono,monospace);font-size:11px;max-height:360px;overflow:auto;margin:4px 0 8px 0";
/// One line of the compare panel. `white-space:pre-wrap` keeps indentation.
pub const DIFF_LINE: &str = "white-space:pre-wrap;overflow-wrap:anywhere;color:var(--text-muted,#c0c0c0)";
/// A line only in this peer's version. ⚠ The glyph, not the colour, is the
/// signal — the colour only repeats it.
pub const DIFF_MINE: &str = "white-space:pre-wrap;overflow-wrap:anywhere;color:var(--accent,#90d0ff)";
/// A line only in the other peer's version.
pub const DIFF_THEIRS: &str = "white-space:pre-wrap;overflow-wrap:anywhere;color:var(--status-warn,#fc9)";
/// A folded run of unchanged lines.
pub const DIFF_SKIPPED: &str = "color:var(--text-dim,#888);font-style:italic";

/// Window title inside a HEADER_ROW (an h2 sharing the row with controls).
pub const TITLE_INLINE: &str = "margin:0;font-size:16px";

/// Body note inside a card — plain explanatory text (larger than HINT).
pub const NOTE: &str = "font-size:13px;margin:8px 0";

/// Right-aligned control row (e.g. a Refresh button above a listing).
pub const ROW_END: &str = "display:flex;flex-wrap:wrap;justify-content:flex-end;gap:4px;margin-bottom:8px";

/// Left-aligned control row — [`ROW_END`]'s mirror, for controls that read with
/// the content rather than against it (a filter-chip bar above a grid).
pub const ROW_START: &str = "display:flex;flex-wrap:wrap;gap:8px;margin-bottom:16px";

/// A left-aligned row of controls sharing a baseline with text beside them (a
/// back button next to a heading, a timestamp next to its two actions).
/// [`ROW_START`] with vertical centring and no bottom margin.
pub const ROW_INLINE: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:8px";

// --- Tab strip (`components::tabs`) ----------------------------------------
// ⭐ **A window with several panes switches between them; it does not stack
// them.** The Feed window stacked three — reading, composing, administering —
// so a publisher with thirty posts put everything else a screen and a half
// below the fold, and getting back to *your own feed* meant scrolling past
// somebody else's. A strip of panes at the top is one click in and one click
// back, from anywhere in the window.
//
// The look is deliberately the [`TOGGLE_ACTIVE`]/[`TOGGLE_INACTIVE`] pair's
// vocabulary (the app's existing two-state control) with an underline instead
// of a border, so a tab reads as *where you are* rather than as *a button you
// pressed*.

/// The row a [`TAB_ACTIVE`]/[`TAB_INACTIVE`] set sits in.
pub const TAB_STRIP: &str = "display:flex;flex-wrap:wrap;gap:2px;\
    border-bottom:1px solid var(--border,#2a2a4e);margin:0 0 12px 0";

/// The pane you are looking at.
pub const TAB_ACTIVE: &str = "background:transparent;color:var(--text,#e0e0e0);\
    border:none;border-bottom:2px solid var(--accent,#3a6ea5);\
    padding:6px 14px;margin-bottom:-1px;cursor:pointer;font-size:13px;font-weight:600";

/// A pane one click away.
pub const TAB_INACTIVE: &str = "background:transparent;color:var(--text-dim,#888);\
    border:none;border-bottom:2px solid transparent;\
    padding:6px 14px;margin-bottom:-1px;cursor:pointer;font-size:13px";

/// A **full-bleed panel body** — the whole window content, scrolling, with its
/// own background. The Apps launcher grid and the Saves panel share it, so the
/// window does not change shape as you move between its views.
///
/// `min-height` (NOT `height:100%`) is the floor: a percentage height collapses
/// in an auto-height tiled window (the `.window` section is content-driven),
/// which cramps the body to the ~200px section minimum. A min-height gives it
/// real space when tiled and, via the `.window-content > *` flex-stretch, still
/// fills a maximized window.
pub const PANEL_SURFACE: &str = "min-height:480px;width:100%;overflow:auto;padding:20px;\
    box-sizing:border-box;background:var(--bg,#101018);color:var(--text,#e2e2ea);\
    font-family:system-ui,-apple-system,sans-serif";

/// The heading at the top of a [`PANEL_SURFACE`] body.
pub const PANEL_TITLE: &str = "font-size:18px;font-weight:600;margin:0 0 16px 2px";

/// A cell holding a nested detail block under the row it belongs to (an
/// expanded list inside a table). Pair with `colspan`.
pub const TD_NESTED: &str = "padding:8px 16px;border-bottom:1px solid var(--border,#333)";

/// The box a row's button opens under that row (S10, `components::row_panel`):
/// a card whose leading edge is the accent, so it reads as the pressed row's.
pub const ROW_PANEL: &str = "margin:4px 0 8px;padding:12px;border-radius:6px;\
    border:1px solid var(--border,#333);border-inline-start:3px solid var(--accent,#90d0ff);\
    background:var(--surface-sunken,#0a0a1a)";
/// The cell holding a [`ROW_PANEL`]; it spans the table.
pub const TD_ROW_PANEL: &str = "padding:0 8px;border-bottom:1px solid var(--border,#333)";

/// Bounded scrolling list region (tree browsers, long listings). Pair with a
/// `data-scroll-key` attribute so scroll position survives rebuilds.
pub const SCROLL_LIST: &str = "margin:4px 0;max-height:260px;overflow:auto";

// Tree-browser rows (`components::tree_row`) — ONE look for every lazy tree
// (Site Editor navigator, File Transfer share browser). Promoted from Site
// Editor's local consts when File Transfer shipped a second bespoke copy (S8).
pub const TREE_ROW: &str = "display:flex;align-items:center;gap:4px;margin:2px 0";
pub const TREE_CARET: &str = "background:transparent;border:none;color:var(--text,#e0e0e0);\
    cursor:pointer;font-size:15px;width:22px;padding:0;line-height:1;flex:0 0 22px";
pub const TREE_NODE: &str = "flex:1 1 auto;text-align:start;background:transparent;\
    color:var(--text,#e0e0e0);border:1px solid transparent;border-radius:4px;\
    padding:3px 8px;font-size:14px;cursor:pointer;overflow:hidden;text-overflow:ellipsis";
/// One shared "selected" highlight (accent border + accent text) so the open
/// page and the selected file read the same across windows.
pub const TREE_NODE_SELECTED: &str = "flex:1 1 auto;text-align:start;background:transparent;\
    color:var(--accent,#3a6ea5);border:2px solid var(--accent,#3a6ea5);\
    border-radius:4px;padding:2px 7px;font-size:14px;font-weight:600;cursor:pointer;\
    overflow:hidden;text-overflow:ellipsis";

/// Section grouping.
pub const SECTION_GROUP: &str = "margin-bottom:12px";

// NOTE: every shared flex row carries `flex-wrap:wrap`. These are
// applied inline, so the responsive stylesheet CANNOT override them on
// narrow screens — without wrap, button/header rows crammed or
// overflowed on mobile across many windows. `flex-wrap:wrap` is a
// no-op when there's room and the single safe project-wide fix.

/// Button row container.
pub const BTN_ROW: &str = "margin:8px 0;display:flex;flex-wrap:wrap;gap:4px";

/// Header with space-between layout.
pub const HEADER_ROW: &str = "display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px";


// --- System Monitor (DESIGN-2026-09-14-c §3) --------------------------------
//
// Text mode: panes are bordered boxes with an inset title, graphs are braille
// text in the accent colour, meters are block characters. Everything is a theme
// token, so all twelve themes get a monitor that matches.

/// The panes, flowing into as many columns as fit and one column on a phone.
pub const MONITOR_GRID: &str = "display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr));\
    gap:10px;margin:8px 0";

/// One pane: a box-drawing-style border with the title set into it.
pub const MONITOR_PANE: &str = "border:1px solid var(--border-strong,#3a3a5e);border-radius:4px;\
    padding:12px 10px 8px;position:relative;min-width:0;font-family:var(--font-mono,monospace);font-size:12px";

/// A pane's title, sitting on its top border.
pub const MONITOR_PANE_TITLE: &str = "position:absolute;top:-8px;inset-inline-start:8px;padding:0 4px;\
    background:var(--bg,#101018);color:var(--accent,#7aa2f7);font-size:11px;font-weight:bold;\
    text-transform:uppercase;letter-spacing:0.05em";

/// A braille graph or block meter. Monospace with braille-capable fallbacks,
/// no line gap, so rows of cells read as one picture.
///
/// **`direction:rtl` is for the overflow, not the text.** The newest samples are
/// at the right; a graph wider than its pane must lose its OLDEST end, and an
/// RTL box overflows to the left. The text inside is set back to LTR by
/// [`MONITOR_GRAPH_TEXT`], so the cells keep their order.
pub const MONITOR_GRAPH: &str = "font-family:\"DejaVu Sans Mono\",\"Noto Sans Symbols 2\",var(--font-mono,monospace);\
    font-size:14px;line-height:1;color:var(--accent,#7aa2f7);white-space:pre;overflow:hidden;letter-spacing:0;\
    direction:rtl;margin:2px 0";

/// The same, for a figure that crossed a warning line.
pub const MONITOR_GRAPH_WARN: &str = "font-family:\"DejaVu Sans Mono\",\"Noto Sans Symbols 2\",var(--font-mono,monospace);\
    font-size:14px;line-height:1;color:var(--status-warn,#e0af68);white-space:pre;overflow:hidden;letter-spacing:0;\
    direction:rtl;margin:2px 0";

/// A meter or a short fixed-width graph: never wider than its box, so it keeps
/// the reading direction and starts at the left.
pub const MONITOR_METER: &str = "font-family:\"DejaVu Sans Mono\",\"Noto Sans Symbols 2\",var(--font-mono,monospace);\
    font-size:14px;line-height:1;color:var(--accent,#7aa2f7);white-space:pre;overflow:hidden;letter-spacing:0;margin:2px 0";

/// [`MONITOR_METER`] past a warning line.
pub const MONITOR_METER_WARN: &str = "font-family:\"DejaVu Sans Mono\",\"Noto Sans Symbols 2\",var(--font-mono,monospace);\
    font-size:14px;line-height:1;color:var(--status-warn,#e0af68);white-space:pre;overflow:hidden;letter-spacing:0;margin:2px 0";

/// The graph's text inside a [`MONITOR_GRAPH`] box — back to left-to-right.
pub const MONITOR_GRAPH_TEXT: &str = "direction:ltr;unicode-bidi:isolate";

/// One labelled figure line.
pub const MONITOR_LINE: &str = "margin:4px 0 0;color:var(--text,#e2e2ea);overflow-wrap:anywhere";

/// Where a figure came from — small and dim, after the figure.
pub const MONITOR_SOURCE: &str = "color:var(--text-faint,#666);font-size:10px";

/// A window header's *running app* label, beside the title: dimmer than the
/// title, truncated rather than wrapped so the header keeps its height.
/// `margin-inline-end:auto` keeps it beside the title in a header that spaces
/// its children apart.
pub const WINDOW_APP_LABEL: &str = "color:var(--text-dim,#888);font-size:12px;margin-inline:6px auto;\
    white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0;flex:0 1 auto";

/// ⭐ **An app card's provenance footnote** — *who published this*, under the
/// description (`crate::domain::apps::sources::PublisherLine`).
///
/// Dimmer and smaller than the description for the reason the operator gave
/// when they asked for it: *"most people just want the software, they don't
/// really care as much where it came from — but where it came from may be
/// relevant too."* So it is on the card and it is not competing with it.
///
/// ⚠ **Truncated, never wrapped.** The grid stretches every card in a row to
/// the tallest (`grid-auto-rows:1fr`) and clamps the description to two lines
/// so cards read as uniform; a host name long enough to wrap would make one
/// card taller and undo that for its whole row.
pub const APP_CARD_SOURCE: &str = "font-size:11px;color:var(--text-muted,#9aa3b2);\
    white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0";

/// ⭐ **An app card's maturity marker** — `maturity:labs` / `maturity:debug`
/// (`B-146`, `crate::domain::apps::facets::Maturity`). A small outlined pill beside the
/// name, in the warning tone: it says *this is not finished*, and it must not
/// compete with the name for the card.
pub const APP_CARD_MATURITY: &str = "flex:0 0 auto;font-size:10px;font-weight:600;\
    text-transform:uppercase;letter-spacing:0.04em;padding:1px 6px;border-radius:999px;\
    border:1px solid var(--status-warn,#fc9);color:var(--status-warn,#fc9);white-space:nowrap";

/// The Apps window's search row: the one box, full width, above the chips.
pub const APP_SEARCH_ROW: &str = "display:flex;align-items:center;gap:8px;margin:0 0 8px;min-width:0";

/// ⭐ **The Apps filter row** (`B-257` U3): the Publisher and Tag selects and
/// the debug checkbox, wrapping onto a second line in a narrow window.
pub const APP_FILTER_ROW: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:8px;margin:0 0 12px;min-width:0";

/// ⭐ **The Apps scope row** (`B-257` U3): the *My apps* · *Search the
/// registry* tabs at the start, *Saves* and *Where these come from* at the end;
/// in a narrow window the buttons wrap under the tabs.
pub const APP_SCOPE_ROW: &str = "display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:8px;margin:0 0 8px;min-width:0";

/// The heading inside [`APP_SCOPE_ROW`] — [`PANEL_TITLE`]'s type without its
/// bottom margin, so it centres against the buttons beside it.
pub const APP_SCOPE_TITLE: &str = "font-size:18px;font-weight:600;margin:0 0 0 2px";

/// The panel buttons at the end of [`APP_SCOPE_ROW`] — pushed to the end even
/// when they wrap onto a line of their own.
pub const APP_SCOPE_PANELS: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:8px;margin-inline-start:auto";

/// ⭐ **The grid item that holds one app card plus its way in** (`B-77`(2)).
///
/// The card itself stays the launching `button.app-card` — *most people just
/// want the software* — and *Details* is a **sibling**, never a child: a button
/// inside a button is invalid markup whose inner click a browser may or may not
/// deliver, and every gate in `tests/e2e_worker.rs` reaches a tile by
/// `button.app-card`. ⚠ `height:100%` so the holder, not the card, is what the
/// grid's `grid-auto-rows:1fr` stretches; the card takes the slack.
pub const APP_CARD_HOLDER: &str =
    "position:relative;display:flex;flex-direction:column;height:100%;min-width:0";

/// ⭐ **An app card's *Details* control, in its corner** (`B-257` U4): a
/// sibling of the card positioned over it, not a bar under every card. 44px
/// square (S9's touch target); the glyph is small, the target is not.
pub const APP_CARD_INFO: &str = "position:absolute;top:2px;right:2px;width:44px;height:44px;\
    display:flex;align-items:center;justify-content:center;padding:0;border:0;border-radius:10px;\
    background:transparent;color:var(--text-dim,#888);font-size:18px;line-height:1;cursor:pointer";

/// A row of small labels on an app (its tags, its marks) — wraps, never
/// scrolls, never pushes the card wider.
pub const APP_LABEL_ROW: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:4px;min-width:0";

/// The List's *App* cell (`B-257` U5): the icon beside the name and its
/// description.
pub const APP_ROW_APP: &str = "display:flex;align-items:center;gap:10px;min-width:0";
/// The name-and-description column inside [`APP_ROW_APP`].
pub const APP_ROW_TEXT: &str = "display:flex;flex-direction:column;gap:2px;min-width:0";

/// [`super::components::progress_bar`]'s track: a thin full-width rail.
pub const PROGRESS_TRACK: &str = "width:100%;max-width:360px;height:6px;border-radius:999px;overflow:hidden;\
    background:var(--surface-hover,#3a3a5e);background:color-mix(in srgb,var(--text-dim,#888) 22%,transparent)";
/// [`super::components::progress_bar`]'s fill — the accent; the width is the value.
pub const PROGRESS_FILL: &str = "height:100%;border-radius:999px;background:var(--accent,#90d0ff);transition:width 0.3s ease;";

/// A tag that is also a control (the List's words, `B-257` U5): a quiet pill,
/// pressable — it sets the Tag filter to its word.
///
/// ⛔ **A tint of the text, never `--surface-sunken`** (operator, 12-02 (d):
/// *"this weird black"*). Sunken is the output-pane well, `#0a0a1a` by default.
pub const TAG_PILL_BUTTON: &str = "display:inline-block;font-size:11px;line-height:1.5;padding:1px 8px;\
    border-radius:999px;background:var(--surface-hover,#3a3a5e);\
    background:color-mix(in srgb,var(--text-dim,#888) 16%,transparent);color:var(--text-muted,#c0c0c0);\
    border:0;white-space:nowrap;cursor:pointer;font-family:inherit";

/// ⭐ **The Icons card's name-and-words column** beside the icon (`B-257`
/// 12-02 (d)): the name, then its words under it, so a card carries no empty
/// band between what it is and where it came from.
pub const APP_CARD_TITLE: &str = "display:flex;flex-direction:column;gap:6px;min-width:0;flex:1";

/// The Icons card's description: two lines, clamped, and two lines tall when
/// shorter, so cards in a row share one height (`B-257` 12-02 (e)).
pub const APP_CARD_DESC: &str = "font-size:12.5px;line-height:1.45;min-height:2.9em;color:var(--text-muted,#9aa3b2);\
    overflow:hidden;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow-wrap:anywhere";

/// The Icons card's provenance and marks, at the foot whatever the height above.
pub const APP_CARD_FOOT: &str = "margin-top:auto;display:flex;flex-direction:column;gap:6px;min-width:0";

/// ⭐ **Where an app stands for this person** (`B-257` U4: *In My apps*,
/// *Available*) — the accent outline, so it reads as a state and not a tag.
pub const STATE_MARK: &str = "display:inline-block;font-size:11px;line-height:1.4;padding:1px 7px;\
    border-radius:999px;border:1px solid var(--accent,#7c7cff);color:var(--accent,#7c7cff);white-space:nowrap";

/// One fact about one app: a dim fixed-width label and the sentence beside it
/// (`crate::domain::apps::detail`). The same `label: value` shape System Overview uses
/// — a detail view is a list of facts, and inventing a second look for it is
/// how two surfaces that mean the same thing end up different.
pub const FACT_ROW: &str = "display:flex;flex-wrap:wrap;gap:8px;margin:3px 0;font-size:13px";
pub const FACT_LABEL: &str = "color:var(--text-dim,#888);min-width:132px;flex:0 0 auto";
pub const FACT_VALUE: &str = "color:var(--text,#ddd);overflow-wrap:anywhere;min-width:0;flex:1";

/// An app's identity under its name in the detail view — `{set}/{id}` and the
/// publisher's short fingerprint. Dim and monospaced-ish by size, because it is
/// an identifier a person compares rather than prose they read.
pub const DETAIL_SUBTITLE: &str =
    "font-size:12px;color:var(--text-dim,#888);margin:-10px 0 12px 2px;overflow-wrap:anywhere";

/// A block of the detail view that is followed by more (the install section,
/// `B-257` I4) — the gap that keeps its last line off the next row's label.
pub const DETAIL_SECTION: &str = "margin:0 0 16px 0";

/// The detail view's words and marks, under the identity line (`B-257` U6).
pub const DETAIL_LABELS: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:6px;margin:0 0 12px 2px";

/// The detail view's description paragraph — the publisher's own words, in a
/// reading column so a long one does not run the width of a maximized window.
pub const DETAIL_BLURB: &str =
    "font-size:13px;color:var(--text-muted,#c0c0c0);margin:0 0 12px;max-width:720px;line-height:1.5";

/// What a figure means, in a sentence — dimmer than the figure, full width.
pub const MONITOR_NOTE: &str = "margin:2px 0 6px;color:var(--text-dim,#888);font-size:11px;line-height:1.35;\
    font-family:system-ui,sans-serif;overflow-wrap:anywhere";

/// The tab pane's headline, by how the tab feels.
pub const MONITOR_FEEL_OK: &str = "margin:0 0 4px;color:var(--status-ok,#9ece6a);font-weight:bold;overflow-wrap:anywhere";
pub const MONITOR_FEEL_WARN: &str = "margin:0 0 4px;color:var(--status-warn,#e0af68);font-weight:bold;overflow-wrap:anywhere";
pub const MONITOR_FEEL_BAD: &str = "margin:0 0 4px;color:var(--status-err,#f7768e);font-weight:bold;overflow-wrap:anywhere";

/// A window row's Show / Close buttons.
pub const MONITOR_ROW_ACTIONS: &str = "display:flex;flex-wrap:wrap;gap:4px;justify-content:flex-end";

/// The explanation drawer: room above the button, and above the pane it opens,
/// whose title is set into its top border.
pub const MONITOR_DRAWER: &str = "margin:14px 0 0;display:flex;flex-direction:column;align-items:flex-start;gap:16px";

// ── The Terminal window (`B-375`) ────────────────────────────────────────────────────────────

/// The window's body: the status line above, the screen filling the rest.
pub const TERM_BODY: &str = "display:flex;flex-direction:column;height:100%;min-height:240px;gap:6px;padding:8px;\
    box-sizing:border-box";

/// The repository file viewer (`dom::codemirror`): the rest of the pane's height, which CodeMirror
/// fills, so a long file scrolls inside it and never the window (operator 12-15 (b): a fixed
/// height clipped it short of the window).
pub const CODE_VIEW: &str = "flex:1 1 auto;min-height:200px;overflow:hidden;\
    border:1px solid var(--border,#333);border-radius:6px";

/// The Repositories window's body: the toolbar above, the tree and the file filling the rest.
pub const REPOS_BODY: &str = "display:flex;flex-direction:column;height:100%;min-height:360px;gap:8px;\
    padding:8px 12px;box-sizing:border-box";

/// A build's log (`dom::builds`): a box of its own height that scrolls, so a long log never makes
/// the window as long as itself (operator 12-16 (i)). Wraps, so no line widens the window.
pub const BUILD_LOG: &str = "background:var(--surface-sunken,#0a0a1a);padding:8px;border-radius:4px;\
    font-family:var(--font-mono,monospace);font-size:12px;line-height:1.35;height:min(420px,55vh);\
    overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere;margin:0";

/// A pick in a window's toolbar (`.fm-toolbar`): it shares the row with the others and shrinks,
/// never [`SELECT`]'s full width, which gave each its own row (operator 12-16 (i): *"four different
/// drop downs take up so much room"*). A long option is cut short in the closed pick.
pub const TOOLBAR_SELECT: &str = "flex:1 1 120px;min-width:0;max-width:280px;width:auto;\
    background:var(--input-bg,#0e0e1e);color:var(--text,#e0e0e0);border:1px solid var(--border-strong,#444);\
    padding:4px 8px;font-size:12px;border-radius:3px;box-sizing:border-box;margin:0;\
    text-overflow:ellipsis";

/// The Builds window's body: the bar above, then its groups, scrolling as one.
pub const BUILDS_BODY: &str = "display:flex;flex-direction:column;height:100%;min-height:360px;gap:8px;\
    padding:8px 12px;box-sizing:border-box;overflow:auto";

/// The screen's frame: the space xterm fills (`dom::xterm`), on the terminal's background.
pub const TERM_SCREEN: &str = "flex:1;min-height:0;overflow:hidden;outline:none;\
    background:var(--term-bg,#0a0a12);border:1px solid var(--border,#333);border-radius:4px;padding:4px";

/// The terminal's font.
pub const TERM_FONT: &str = "var(--font-mono,monospace)";

/// The 16 ANSI colours, each a token with its xterm default.
pub const TERM_ANSI: [&str; 16] = [
    "var(--term-ansi-0,#000000)",
    "var(--term-ansi-1,#cd3131)",
    "var(--term-ansi-2,#0dbc79)",
    "var(--term-ansi-3,#e5e510)",
    "var(--term-ansi-4,#2472c8)",
    "var(--term-ansi-5,#bc3fbc)",
    "var(--term-ansi-6,#11a8cd)",
    "var(--term-ansi-7,#e5e5e5)",
    "var(--term-ansi-8,#666666)",
    "var(--term-ansi-9,#f14c4c)",
    "var(--term-ansi-10,#23d18b)",
    "var(--term-ansi-11,#f5f543)",
    "var(--term-ansi-12,#3b8eea)",
    "var(--term-ansi-13,#d670d6)",
    "var(--term-ansi-14,#29b8db)",
    "var(--term-ansi-15,#ffffff)",
];

/// The terminal's default foreground and background, as tokens.
pub const TERM_FG: &str = "var(--term-fg,#d0d0d0)";
pub const TERM_BG: &str = "var(--term-bg,#0a0a12)";

// --- The User Guide (`dom/guide.rs`, toolset model §5) ---------------------

/// The Guide's page: a column, wide enough to read, never wider than the window, centred in a wide one.
pub const GUIDE_SURFACE: &str = "padding:16px;display:flex;flex-direction:column;gap:12px;min-width:0;max-width:920px;\
    width:100%;box-sizing:border-box;margin-inline:auto";
/// The row at the top of every page but home: back, the two top levels, and the search box.
pub const GUIDE_ROW: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:8px";
/// The search box's place in that row: it takes what the buttons leave, and wraps under them when narrow.
pub const GUIDE_ROW_SEARCH: &str = "flex:1 1 180px;min-width:0;display:flex";

/// The greeting and a topic's intro: the page's first sentence, a little larger than body text.
pub const GUIDE_GREETING: &str = "margin:0;font-size:14px;line-height:1.5;color:var(--text,#e2e2ea);overflow-wrap:anywhere";
/// The big cards' grid: as many columns as fit, every card in a row one height (S9: one column on a phone).
pub const GUIDE_GRID: &str = "display:grid;grid-template-columns:repeat(auto-fill,minmax(180px,1fr));grid-auto-rows:1fr;gap:12px";
/// [`super::components::card_button`]: icon, title, a line — the Apps card's shape, pressable as a whole.
pub const GUIDE_CARD: &str = "display:flex;flex-direction:column;align-items:flex-start;gap:8px;height:100%;min-height:44px;\
    text-align:start;cursor:pointer;box-sizing:border-box;padding:16px;border-radius:14px;\
    border:1px solid var(--border,#2a2a3e);background:var(--surface,#1a1a26);color:var(--text,#e2e2ea);font-family:inherit";
/// A big card's title.
pub const GUIDE_CARD_TITLE: &str = "font-size:16px;font-weight:600;line-height:1.3";
/// A big card's line under the title.
pub const GUIDE_CARD_ABOUT: &str = "font-size:12.5px;line-height:1.45;color:var(--text-muted,#9aa3b2);overflow-wrap:anywhere";
/// A topic's heading row: its icon beside its title.
/// A guide's paragraphs: how the thing works, before what to do (operator 12-22). Kept to a reading width.
pub const GUIDE_BODY: &str = "display:flex;flex-direction:column;gap:10px;max-width:72ch";
pub const GUIDE_TOPIC_HEAD: &str = "display:flex;align-items:center;gap:12px;min-width:0";
/// A task's numbered steps.
pub const GUIDE_STEPS: &str = "margin:0;padding-inline-start:20px;display:flex;flex-direction:column;gap:10px";
/// One step: its sentence, then its button and the command it runs, wrapping in a narrow window.
pub const GUIDE_STEP: &str = "display:flex;flex-wrap:wrap;align-items:center;gap:8px;min-width:0;overflow-wrap:anywhere";
/// The command a step's button runs, shown so a person can type it next time.
pub const GUIDE_COMMAND: &str = "font-family:var(--font-mono,monospace);font-size:11px;color:var(--text-dim,#888)";
/// A task card's *In the shell* block: set apart from the steps by a rule above it.
pub const GUIDE_SHELL: &str =
    "margin-top:12px;padding-top:10px;border-top:1px solid var(--border,#333);display:flex;flex-direction:column;gap:4px;min-width:0";
/// Its label.
pub const GUIDE_SHELL_LABEL: &str = "font-size:11px;font-weight:600;text-transform:uppercase;letter-spacing:.04em;color:var(--text-dim,#888)";
/// One line a person types: the terminal's face, wrapping a long path rather than widening the card.
pub const GUIDE_SHELL_LINE: &str = "display:block;font-family:var(--font-mono,monospace);font-size:12px;padding:3px 8px;border-radius:4px;background:var(--input-bg,#0e0e1e);color:var(--text,#e0e0e0);overflow-wrap:anywhere;user-select:all";

// -- Theme Editor samples (`dom::theme_editor`, 12-19 (f)) --

/// The two samples side by side, stacking on a narrow window.
pub const THEME_SAMPLES: &str = "display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,320px),1fr));\
gap:12px;margin:8px 0 12px";
/// A sample's caption.
pub const THEME_SAMPLE_CAPTION: &str = "font-size:12px;font-weight:bold;color:var(--text-dim,#888);margin:0 0 4px";
/// The desktop sample: the app's base in the theme (its tokens are set on this element, so every `var(--…)`
/// inside it reads the theme and nothing outside it changes).
pub const THEME_SAMPLE_DESK: &str = "background:var(--bg,#1a1a2e);color:var(--text,#e0e0e0);\
font-family:var(--font-ui,system-ui,sans-serif);font-size:var(--fs-base,14px);padding:12px;border-radius:6px;\
border:1px solid var(--border-strong,#444);min-height:240px";
/// The sample window inside it.
pub const THEME_SAMPLE_WINDOW: &str = "background:var(--surface-max,#14141c);border:1px solid var(--border,#333);\
border-radius:6px;overflow:hidden";
/// The sample window's title bar.
pub const THEME_SAMPLE_HEADER: &str = "background:var(--surface-header,#1e1e3e);color:var(--title-muted,#a0a0c0);\
padding:6px 10px;font-weight:600;border-bottom:1px solid var(--border,#333)";
/// The sample window's body.
pub const THEME_SAMPLE_BODY: &str = "padding:10px;display:flex;flex-direction:column;gap:8px";
/// Muted text in the sample.
pub const THEME_SAMPLE_MUTED: &str = "color:var(--text-dim,#888);font-size:12px";
/// A link in the sample.
pub const THEME_SAMPLE_LINK: &str = "color:var(--accent,#90d0ff);text-decoration:underline";
/// The three status words in the sample.
pub const THEME_SAMPLE_OK: &str = "color:var(--status-ok,#6c6)";
pub const THEME_SAMPLE_WARN: &str = "color:var(--status-warn,#fc9)";
pub const THEME_SAMPLE_ERR: &str = "color:var(--status-err,#f66)";
/// The sample page: its own document in a frame with no scripts.
pub const THEME_SAMPLE_FRAME: &str = "width:100%;height:420px;border:1px solid var(--border-strong,#444);\
border-radius:6px;background:var(--bg-body,#111)";
/// The gallery's cards.
pub const THEME_GALLERY_GRID: &str = "display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));\
gap:6px;margin:4px 0 12px";
/// One gallery card (a button).
pub const THEME_GALLERY_CARD: &str = "display:flex;flex-direction:column;align-items:stretch;gap:4px;text-align:start;\
padding:6px;cursor:pointer;background:var(--surface,#2a2a4e);color:var(--text,#e0e0e0);\
border:1px solid var(--border,#333);border-radius:6px;font:inherit;font-size:12px";
/// The card of the theme shown.
pub const THEME_GALLERY_CARD_SELECTED: &str = "display:flex;flex-direction:column;align-items:stretch;gap:4px;\
text-align:start;padding:6px;cursor:pointer;background:var(--selected-bg,#2a4a6e);color:var(--text,#e0e0e0);\
border:1px solid var(--accent,#90d0ff);border-radius:6px;font:inherit;font-size:12px";
/// A card's row of colours.
pub const THEME_SWATCH_ROW: &str = "display:flex;height:16px;border-radius:3px;overflow:hidden;\
border:1px solid var(--border,#333)";
/// One colour in it (its background is the colour, set as data).
pub const THEME_SWATCH: &str = "flex:1 1 0";
/// The Site Browser rail's *Show sites in* choice: the rail's width, the app's colours.
pub const RAIL_SELECT: &str = "display:block;width:100%;box-sizing:border-box;font-size:12px;padding:3px 4px;\
background:var(--input-bg,#0e0e1e);color:var(--text,#e0e0e0);border:1px solid var(--border,#333);border-radius:4px";
/// A site theme as text: its sheet, or its whole record in CBOR diagnostic notation (both editable).
pub const THEME_TEXT: &str = "display:block;width:100%;min-height:260px;background:var(--input-bg,#0e0e1e);\
color:var(--text,#e0e0e0);border:1px solid var(--border-strong,#444);padding:8px;border-radius:4px;\
font-family:var(--font-mono,monospace);font-size:12px;line-height:1.45;white-space:pre;overflow:auto;\
box-sizing:border-box;margin:4px 0;resize:vertical;tab-size:2";
/// The site editor's sample page stays in view while the values beside it scroll.
pub const THEME_SAMPLE_STICKY: &str = "position:sticky;top:8px;align-self:start";

// --- My Peers' map (`DESIGN-2026-12-21-b` §2) ---------------------------------------------------
// SVG paints through `style`, because a presentation attribute cannot read a CSS variable.

/// The map itself: full width, its height from the viewBox. Which of the two drawings shows is the
/// stylesheet's (`.mp-map-wide`, `.mp-map-narrow`), so neither sets `display` here.
pub const MAP_SVG: &str = "width:100%;max-width:640px;height:auto;margin:4px 0 8px 0;\
background:var(--surface-sunken,#14161a);border:1px solid var(--border,#333);border-radius:6px";
/// The tree, on a phone: a narrow viewBox drawn at up to 300 px, so a name reads at about 16 px.
pub const MAP_SVG_TREE: &str = "width:100%;max-width:300px;height:auto;margin:4px 0 8px 0;\
background:var(--surface-sunken,#14161a);border:1px solid var(--border,#333);border-radius:6px";
/// A peer's box.
pub const MAP_NODE: &str = "fill:var(--surface,#1e2126);stroke:var(--border-strong,#555);stroke-width:1.2;cursor:pointer";
/// The picked peer's box.
pub const MAP_NODE_PICKED: &str = "fill:var(--selected-bg,#24324a);stroke:var(--accent,#4a90d9);stroke-width:2.5;cursor:pointer";
/// *You*.
pub const MAP_NODE_YOU: &str = "fill:var(--accent,#4a90d9);stroke:var(--accent,#4a90d9);stroke-width:1.2;cursor:pointer";
/// *You*, picked.
pub const MAP_NODE_YOU_PICKED: &str = "fill:var(--accent,#4a90d9);stroke:var(--text,#e0e0e0);stroke-width:2.5;cursor:pointer";
/// Not asked what it is yet: dashed.
pub const MAP_NODE_UNKNOWN: &str = "fill:var(--surface,#1e2126);stroke:var(--border-strong,#555);stroke-width:1.2;\
stroke-dasharray:4 3;cursor:pointer";
/// A node's name.
pub const MAP_TEXT: &str = "fill:var(--text,#e0e0e0);font-size:13px;font-family:var(--font-ui,sans-serif);pointer-events:none";
/// *You*'s name, on the accent.
pub const MAP_TEXT_YOU: &str = "fill:var(--accent-text,#fff);font-size:13px;font-weight:600;font-family:var(--font-ui,sans-serif);\
pointer-events:none";
/// The link dot: connected, connecting, not connected.
pub const MAP_DOT_UP: &str = "fill:var(--status-ok,#4c4)";
pub const MAP_DOT_DIALING: &str = "fill:var(--status-warn,#fc9)";
pub const MAP_DOT_DOWN: &str = "fill:var(--text-faint,#666)";
/// A link up now, and one being dialed.
pub const MAP_EDGE_UP: &str = "fill:none;stroke:var(--status-ok,#4c4);stroke-width:1.6;opacity:0.8";
pub const MAP_EDGE_DIALING: &str = "fill:none;stroke:var(--status-warn,#fc9);stroke-width:1.6;stroke-dasharray:5 4";
/// A peer not reached now: drawn, faded.
pub const MAP_GROUP_DOWN: &str = "opacity:0.55";
/// The checks' badge on *You*.
pub const MAP_BADGE: &str = "fill:var(--status-warn,#fc9);stroke:var(--surface-sunken,#14161a);stroke-width:2";
pub const MAP_BADGE_TEXT: &str = "fill:var(--bg,#111);font-size:11px;font-weight:700;font-family:var(--font-ui,sans-serif);pointer-events:none";
/// What a peer is, drawn beside its name (a screen, a globe, a question mark): line art in the dim text colour.
pub const MAP_ICON: &str = "fill:none;stroke:var(--text-dim,#888);stroke-width:1.4;pointer-events:none";
pub const MAP_ICON_TEXT: &str = "fill:var(--text-dim,#888);stroke:none;font-size:12px;font-weight:700;\
font-family:var(--font-ui,sans-serif)";
/// The manage mark (⚙) on a computer you manage.
pub const MAP_MARK: &str = "fill:var(--text-dim,#888);font-size:12px;pointer-events:none";
