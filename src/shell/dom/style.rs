//! CSS for the DOM renderer, injected into the Shadow DOM.

/// The stylesheet as injected: [`DOM_STYLES`] with S9's one narrow width
/// (`windowing_mode::NARROW_CONTENT_PX`) put where every `@container` rule
/// names `NARROW_CONTENT` — so a container rule cannot carry a width of its
/// own (`the_narrow_token_is_the_only_container_width`).
pub fn styles() -> String {
    DOM_STYLES.replace(
        "NARROW_CONTENT",
        &format!("{}px", crate::shell::windowing::windowing_mode::NARROW_CONTENT_PX),
    )
}

pub const DOM_STYLES: &str = r#"
:host {
    display: block;
    height: 100%;
    font-family: var(--font-ui, system-ui, -apple-system, sans-serif);
    font-size: 14px;
    color: var(--text, #e0e0e0);
    background: var(--bg, #1a1a2e);
    /* Inherit the document `color-scheme` (set per-theme in the :root
       block, theme_tokens::root_block) across the shadow boundary, so
       native controls inside windows render in the active scheme. */
    color-scheme: inherit;
}

/* Native form controls. The CLOSED <select> is themed inline (theme::SELECT),
   but the OPENED popup + its <option> rows are drawn natively — WebKitGTK
   (Tauri) ignores the inline style there and falls back to system chrome,
   giving unreadable pale-on-pale option text under the dark UI. Style the
   options explicitly (belt-and-suspenders alongside the :root color-scheme)
   so the popup is legible on every WebView. Chromium/Firefox were already OK. */
select {
    color-scheme: inherit;
}
select option,
select optgroup {
    background-color: var(--input-bg, #0e0e1e);
    color: var(--text, #e0e0e0);
}

/* A button that reads as text until hovered (`ButtonKind::Plain`). */
.btn-plain {
    background: transparent;
    border: none;
    color: inherit;
    font: inherit;
    padding: 4px 6px;
    border-radius: 4px;
    cursor: pointer;
    text-align: start;
}
.btn-plain:hover { background: var(--surface-hover, #2f2f52); }
.btn-plain:focus-visible { outline: 2px solid var(--accent, #7aa2f7); outline-offset: 1px; }
.btn-plain[disabled] { opacity: .45; cursor: default; background: transparent; }

/* ── The file manager (`B-131`) ─────────────────────────────────────────────
   A sidebar of places beside one pane: toolbar, breadcrumb, list, foot.
   Standard OS shape on purpose — a person should not have to learn it. */
.fm-wrap { container-type: inline-size; }
.fm-list-wrap { container-type: inline-size; max-width: 100%; }
.fm {
    display: grid;
    grid-template-columns: minmax(150px, 190px) 1fr;
    gap: 12px;
    min-height: 360px;
}
.fm-side {
    display: flex;
    flex-direction: column;
    gap: 2px;
    border-inline-end: 1px solid var(--border, #333);
    padding-inline-end: 8px;
}
.fm-side .btn-plain {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
}
.fm-side .btn-plain[aria-pressed="true"] {
    background: var(--selected-bg, #2a3a5e);
    color: var(--text, #e0e0e0);
}
.fm-side-count { margin-inline-start: auto; font-size: 11px; color: var(--text-dim, #888); }
.fm-side-group {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: .04em;
    color: var(--text-dim, #888);
    margin: 12px 8px 4px;
}
.fm-main { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
/* A tree beside a pane, an editor's shape (Repositories): both fill the window's height and scroll
   on their own, so a long file or a deep tree never scrolls the window. */
.fm-split {
    display: grid;
    grid-template-columns: minmax(160px, 26%) minmax(0, 1fr);
    grid-template-rows: minmax(320px, 1fr);
    gap: 8px;
    flex: 1 1 auto;
    min-height: 0;
}
/* Neither side's content sizes the rows (`contain: size`): a long file or a deep tree scrolls inside
   its own side, in either layout. Without it the stacked layout grew to the file's length (operator
   12-16 (i): "blows out the window as long as the file"). */
.fm-split > .fm-tree, .fm-split > .fm-pane { contain: size; }
.fm-tree {
    display: flex;
    flex-direction: column;
    overflow: auto;
    min-height: 0;
    border-inline-end: 1px solid var(--border, #333);
    padding-inline-end: 4px;
    font-size: 13px;
}
.fm-tree .btn-plain {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding-block: 3px;
    padding-inline-end: 6px;
    white-space: nowrap;
}
.fm-tree .btn-plain[aria-pressed="true"] { background: var(--selected-bg, #2a3a5e); color: var(--text, #e0e0e0); }
.fm-tree-mark { display: inline-block; width: 10px; flex: 0 0 auto; color: var(--text-dim, #888); }
.fm-tree-name { overflow: hidden; text-overflow: ellipsis; }
.fm-pane { display: flex; flex-direction: column; gap: 6px; min-width: 0; min-height: 0; }
.fm-pane-head { display: flex; align-items: center; gap: 8px; }
.fm-pane-head .fm-pane-path { flex: 1 1 auto; min-width: 0; }
.fm-pane-head > button { flex: 0 0 auto; }
.fm-pane-path { font-size: 12px; color: var(--text-muted, #aaa); overflow-wrap: anywhere; }
.fm-toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
.fm-toolbar .fm-spacer { flex: 1 1 auto; }
.fm-tool-icon, .fm-icon { display: inline-flex; flex: 0 0 auto; }
.fm-toolbar .btn-plain { display: inline-flex; align-items: center; gap: 6px; }
.fm-search {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--text-dim, #888);
    min-width: 160px;
    flex: 0 1 240px;
}
.fm-search input { margin: 0; }
.fm-kinds { display: flex; flex-wrap: wrap; gap: 4px; }
.fm-crumbs { display: flex; flex-wrap: wrap; align-items: center; gap: 2px; font-size: 13px; }
.fm-crumb-sep { color: var(--text-faint, #666); padding: 0 2px; }
.fm-crumb-here { padding: 4px 6px; font-weight: 600; }
.fm-list { width: 100%; border-collapse: collapse; font-size: 13px; }
.fm-list th {
    text-align: start;
    font-weight: normal;
    font-size: 11px;
    color: var(--text-dim, #888);
    padding: 4px 6px;
    border-bottom: 1px solid var(--border, #333);
}
.fm-list td { padding: 3px 6px; border-bottom: 1px solid var(--border, #2a2a3e); vertical-align: middle; }
.fm-list tr:hover td { background: var(--surface-hover, #23233f); }
.fm-list .fm-num { text-align: end; white-space: nowrap; color: var(--text-muted, #aaa); width: 1%; padding-inline-end: 16px; }
.fm-list .fm-kind { white-space: nowrap; color: var(--text-muted, #aaa); width: 1%; padding-inline-end: 16px; }
.fm-list td:last-child { width: 1%; white-space: nowrap; }
/* S10 (`B-414`): Rename, Delete, Open with and an app's access open under the row pressed. */
.fm-list tr.eb-row-open > td { background: var(--surface-hover, #23233f); }
.fm-list tr.eb-row-panel > td, .fm-list tr.eb-row-panel:hover > td { width: auto; white-space: normal; background: none; }
/* Row actions appear on the row a person points at or tabs into, as in every
   desktop file manager; a touch screen has no hover, so there they stay. */
@media (hover: hover) {
    .fm-list tbody tr .fm-actions { opacity: 0; }
    .fm-list tbody tr:hover .fm-actions,
    .fm-list tbody tr.eb-row-open .fm-actions,
    .fm-list tbody tr:focus-within .fm-actions { opacity: 1; }
}
.fm-name { display: flex; align-items: center; gap: 8px; min-width: 0; }
.fm-name .btn-plain { display: inline-flex; align-items: center; gap: 8px; min-width: 0; overflow-wrap: anywhere; }
.fm-name-text { display: flex; flex-direction: column; min-width: 0; }
.fm-detail { font-size: 11px; color: var(--text-dim, #888); }
.fm-actions { display: flex; flex-wrap: nowrap; align-items: center; justify-content: flex-end; gap: 2px; }
.fm-actions .btn-plain { font-size: 12px; color: var(--text-muted, #aaa); padding: 2px 6px; }
.fm-actions .btn-plain.fm-danger { color: var(--status-err, #f66); }
.fm-actions details { position: relative; margin: 0; }
.fm-actions summary { list-style: none; cursor: pointer; font-size: 12px; color: var(--text-muted, #aaa); padding: 2px 6px; border-radius: 4px; }
.fm-actions summary::-webkit-details-marker { display: none; }
.fm-actions summary:hover { background: var(--surface-hover, #2f2f52); }
.fm-actions details[open] > div {
    position: absolute;
    inset-inline-end: 0;
    z-index: 3;
    display: flex;
    flex-direction: column;
    min-width: 170px;
    padding: 4px;
    background: var(--surface, #2a2a4e);
    border: 1px solid var(--border-strong, #3a3a5e);
    border-radius: 6px;
}
.fm-icon[data-kind="folder"] { color: var(--accent, #7aa2f7); }
.fm-icon[data-kind="folder"] .fill { fill: currentColor; fill-opacity: .22; }
.fm-icon[data-kind="picture"] { color: var(--status-ok, #9ece6a); }
.fm-icon[data-kind="spreadsheet"] { color: var(--accent-green, #73daca); }
.fm-icon[data-kind="presentation"], .fm-icon[data-kind="video"] { color: var(--status-warn, #e0af68); }
.fm-icon[data-kind="sound"] { color: var(--accent-2, #bb9af7); }
.fm-icon[data-kind="code"] { color: var(--status-info, #7dcfff); }
.fm-icon[data-kind="document"], .fm-icon[data-kind="archive"], .fm-icon[data-kind="other"] { color: var(--text-muted, #aaa); }
.fm-foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px;
    border: 1px solid var(--border-strong, #3a3a5e);
    border-radius: 6px;
    background: var(--surface-sunken, #12122a);
}
.fm-foot input { flex: 1 1 200px; margin: 0; }
.fm-foot-text { flex: 1 1 auto; }
.fm-status { font-size: 12px; color: var(--text-dim, #888); }
.fm-wrap[data-drop-over] .fm-main { outline: 2px dashed var(--accent, #7aa2f7); outline-offset: 4px; }
@container (max-width: NARROW_CONTENT) {
    .fm { grid-template-columns: 1fr; }
    .fm-split { grid-template-columns: 1fr; grid-template-rows: minmax(120px, 35%) minmax(240px, 1fr); }
    .fm-tree { border-inline-end: none; border-bottom: 1px solid var(--border, #333); padding: 0 0 4px; }
    .fm-side { flex-direction: row; flex-wrap: wrap; border-inline-end: none; border-bottom: 1px solid var(--border, #333); padding: 0 0 6px; }
    .fm-side .btn-plain { width: auto; }
    .fm-side-group { display: none; }
}
/* S9 (`B-239`): a narrow file list — the name and the size on one line, the
   actions on their own line below, wrapping; never a row wider than the window. */
@container (max-width: NARROW_CONTENT) {
    .fm-list .fm-kind, .fm-list th.fm-kind { display: none; }
    .fm-list thead { display: none; }
    .fm-list, .fm-list tbody { display: block; }
    .fm-list tr { display: grid; grid-template-columns: minmax(0, 1fr) auto; border-bottom: 1px solid var(--border, #2a2a3e); }
    .fm-list td { border-bottom: none; min-width: 0; overflow-wrap: anywhere; }
    .fm-list td:last-child { grid-column: 1 / -1; width: auto; white-space: normal; }
    .fm-list td:last-child .fm-actions { opacity: 1; flex-wrap: wrap; }
}
/* S9 (`B-239`): `components::table` below the narrow token — one card per
   record, each cell on its own line under its column's name (`data-label`,
   `components::label_table_cells`). `!important` because the cells carry
   inline styles; nothing else here needs it. */
.eb-table-wrap { container-type: inline-size; }
/* S10 (`components::row_panel`): the row whose button opened the panel below it. */
.eb-table tr.eb-row-open > td { background: var(--surface-hover, #24243e); }
@container (max-width: NARROW_CONTENT) {
    .eb-table, .eb-table tbody, .eb-table tr, .eb-table td { display: block; }
    .eb-table thead { display: none; }
    .eb-table tr {
        border: 1px solid var(--border, #333);
        border-radius: 6px;
        padding: 6px 8px;
        margin-bottom: 8px;
    }
    .eb-table td {
        border: none !important;
        padding: 2px 0 !important;
        white-space: normal !important;
        overflow-wrap: anywhere;
        min-width: 0;
    }
    .eb-table tr.peer-group { border: none; padding: 8px 0 0; margin: 0; }
    /* S10: the panel a row opened sits on that row's card, not as a card of its own. */
    .eb-table tr.eb-row-panel { border: none; padding: 0; margin: -6px 0 8px; }
    .eb-table td[data-label]::before {
        content: attr(data-label);
        display: block;
        font-size: 11px;
        font-weight: 600;
        text-transform: uppercase;
        letter-spacing: 0.05em;
        color: var(--text-dim, #888);
    }
}

/* ⭐ Chat (12-21 (o), operator: "where's the left side panel for all the rooms?"): the shape every
   chat app has — the rooms and the people down the left, the conversation picked filling the rest.
   Picking a row IS switching: there is no "leave, then pick" step. */
/* A side panel, a bar the person drags, the main pane (`components::side_split`). */
.pane-split {
    display: flex;
    height: 100%;
    min-height: 0;
    box-sizing: border-box;
}
.pane-split > :first-child { flex: 0 0 auto; min-width: 0; }
.pane-split > :last-child { flex: 1 1 auto; min-width: 0; }
.pane-grip {
    flex: 0 0 9px;
    cursor: ew-resize;
    display: flex;
    align-items: center;
    justify-content: center;
    touch-action: none;
}
.pane-grip::after {
    content: "";
    width: 3px;
    height: 32px;
    border-radius: 2px;
    background: var(--border-strong, #444);
}
.pane-grip:hover::after, .pane-grip:focus-visible::after { background: var(--accent, #90d0ff); }
.pane-grip:focus-visible { outline: none; }
.chat {
    height: 100%;
    min-height: 360px;
    box-sizing: border-box;
    container-type: inline-size;
}
/* S9 (`B-427`, found by `every_window_fits_a_phone` at 320 px, 12-21 (s)): below the narrow token the side
   panel sits above the conversation, full width, and the bar goes; the conversation had been crushed to
   32 px beside a 240 px side. `!important` because the side's width is an inline style the bar writes. */
@container (max-width: NARROW_CONTENT) {
    .pane-split { flex-direction: column; }
    .pane-split > :first-child {
        width: auto !important;
        max-height: 40%;
        border-inline-end: none;
        border-bottom: 1px solid var(--border, #2a2a3a);
    }
    .pane-grip { display: none; }
}
.chat-side {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 8px 6px;
    overflow: auto;
    background: var(--surface, #16161f);
    border-inline-end: 1px solid var(--border, #2a2a3a);
}
.chat-side-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    margin: 8px 4px 2px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-dim, #888);
}
.chat-side-head:first-child { margin-top: 0; }
.chat-side-row {
    display: block;
    width: 100%;
    text-align: start;
    padding: 4px 8px;
    border-radius: 4px;
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-muted, #a0a0b0);
}
.chat-side-row[aria-current="true"] {
    background: var(--selected-bg, #2a3550);
    color: var(--text, #e0e0e0);
    font-weight: 600;
}
.chat-side-hint {
    margin: 2px 8px;
    font-size: 12px;
    color: var(--text-faint, #666);
}
.chat-side-foot {
    margin-top: auto;
    padding-top: 8px;
    display: flex;
    flex-direction: column;
    gap: 4px;
}
.chat-main {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 10px 12px;
    box-sizing: border-box;
}
.chat-head {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
}
.chat-head-title {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 15px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.chat-head-id {
    font-family: var(--font-mono, monospace);
    font-size: 10px;
    color: var(--text-faint, #666);
    margin: 2px 0 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex-shrink: 0;
}
.chat-messages {
    background: var(--surface-sunken, #0a0a1a);
    padding: 8px;
    border-radius: 4px;
    flex: 1 1 0;
    min-height: 120px;
    overflow: auto;
    margin: 0;
}
.chat-messages { display: flex; flex-direction: column; gap: 2px; }
.chat-msg {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    max-width: 75%;
    align-self: flex-start;
}
.chat-msg-mine { align-items: flex-end; align-self: flex-end; }
.chat-msg-who {
    font-size: 11px;
    color: var(--text-dim, #888);
    margin: 6px 4px 2px;
}
.chat-msg-body {
    padding: 6px 10px;
    border-radius: 12px;
    font-size: 13px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: var(--surface, #16161f);
    color: var(--text, #e0e0e0);
    border: 1px solid var(--border, #2a2a3a);
}
.chat-msg-mine .chat-msg-body {
    background: var(--btn-primary-bg, #24304a);
    border-color: var(--btn-primary-border, #3a4d7a);
}
.chat-pick {
    flex: 1 1 auto;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-faint, #666);
    font-size: 13px;
    text-align: center;
}

.chat-start-error {
    font-size: 12px;
    color: var(--status-err, #f66);
    margin-inline-start: 6px;
}

/* Conversation reachability row — who is here, and can we reach them. The
   chips themselves come from `components::conn_chip`; these rules only lay
   the row out, so the status vocabulary stays defined in exactly one place. */
.chat-reach {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-bottom: 6px;
    flex-shrink: 0;
}

.chat-reach-cell {
    display: inline-flex;
    align-items: center;
    gap: 4px;
}

.chat-reach-name {
    font-size: 11px;
    color: var(--text-dim, #888);
}


.window-manager {
    display: flex;
    width: 100%;
    height: 100%;
    overflow: hidden;
    /* Never scrollable: the menu lives in here, ABOVE the window area, so a
       scrolled window-manager is the menu gone with no way back (B-276). */
    overflow: clip;
    /* Containing block for a maximized window surface (inset:0 below), and for
       desktop mode's start-menu popup. */
    position: relative;
    /* ⚠ Declared HERE, not on `.taskbar`, because the start-menu popup reads it
       and a custom property inherits DOWN, never sideways to a sibling. The
       taskbar's height and the popup's offset are one number. */
    --taskbar-h: 34px;
}

/* The command palette (toolset model §4b): Alt+K, a search over every command, over everything — above a
   maximized window too. NOT `.command-palette` below, which is the sidebar menu's older name. */
.cmd-palette {
    position: fixed;
    inset: 0;
    z-index: 10000;
    display: none;
    align-items: flex-start;
    justify-content: center;
    padding-top: 12vh;
    background: rgba(0, 0, 0, 0.35);
}
.cmd-palette[data-open] {
    display: flex;
}
.cmd-palette-box {
    width: min(640px, 92vw);
    max-height: 72vh;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
    background: var(--surface-header, #1e1e3e);
    border: 1px solid var(--border-strong, #444);
    border-radius: 8px;
    box-shadow: 0 8px 32px rgba(0, 0, 0, 0.5);
}
.cmd-palette-ask {
    font-size: 13px;
    color: var(--status-warn, #fc9);
}
.cmd-palette-ask[data-class="destroy"] {
    color: var(--status-err, #f66);
}
.cmd-palette-ask:empty,
.cmd-palette-output:empty {
    display: none;
}
.cmd-palette-list {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    flex: 1 1 auto;
    min-height: 0;
}
.cmd-palette-row {
    display: flex;
    gap: 12px;
    align-items: baseline;
    padding: 4px 8px;
    border-radius: 4px;
    cursor: pointer;
}
.cmd-palette-row:hover {
    background: var(--surface-hover, #3a3a5e);
}
.cmd-palette-row[aria-selected="true"] {
    background: var(--selected-bg, #2a4a6e);
}
.cmd-palette-line {
    font-family: var(--font-mono, monospace);
    font-size: 13px;
    white-space: nowrap;
}
.cmd-palette-about {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 12px;
    color: var(--text-dim, #888);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
/* A handler the palette's own peer lacks: dimmed and said, never hidden — the line may address a peer that has
   it (§4b). Dimmed by colour AND said in words, so it never rests on colour alone. */
.cmd-palette-row[data-elsewhere] .cmd-palette-line { color: var(--text-dim, #888); }
.cmd-palette-elsewhere {
    flex: 0 0 auto;
    font-size: 11px;
    color: var(--text-faint, #7e8696);
    white-space: nowrap;
}
.cmd-palette-empty {
    padding: 4px 8px;
    font-size: 12px;
    color: var(--text-dim, #888);
}
/* *Open in Shell* under the output: shows what the palette ran in a Shell. */
.cmd-palette-to-shell {
    align-self: flex-start;
}
.cmd-palette-to-shell[hidden] {
    display: none;
}
.cmd-palette-output {
    margin: 0;
    max-height: 30vh;
    overflow: auto;
    padding: 8px;
    border-radius: 4px;
    font-size: 11px;
    white-space: pre-wrap;
    background: var(--surface-sunken, #0a0a1a);
}

/* Command palette — left sidebar */
.command-palette {
    width: 180px;
    min-width: 140px;
    border-inline-end: 1px solid var(--border, #333);
    padding: 8px;
    overflow-y: auto;
    flex-shrink: 0;
}

.command-palette summary {
    cursor: pointer;
    font-size: 15px;
    font-weight: bold;
    padding: 6px 4px;
    user-select: none;
    border-radius: 3px;
}

.command-palette summary::-webkit-details-marker {
    margin-inline-end: 6px;
}

.command-palette summary:hover {
    color: var(--accent, #90d0ff);
}

.command-palette h3 {
    margin: 10px 0 4px 0;
    font-size: 13px;
    color: var(--text-dim, #888);
}

/* Mobile-collapse wrapper. On desktop the whole palette is the sidebar, so the
   toggle bar is hidden and both panels always show. The mobile @media block
   flips this: a split bar (☰ Menu | Open Windows) appears and the two panels
   (.palette-body / .palette-windows) collapse behind their own toggles. */
.palette-bar,
.palette-toggle,
.palette-windows-toggle {
    display: none;
}

.palette-body,
.palette-windows {
    display: block;
}

/* Per-panel header bar — desktop hides it (the sidebar already has structure);
   mobile shows it to separate the menu from the open-windows list. */
.palette-panel-head {
    display: none;
}

/* Collapsible menu group (Apps & Content / System / Developer / Open Windows).
   The summary is the group header; its disclosure triangle is the affordance. */
.palette-group {
    margin-bottom: 6px;
}

.palette-group > summary {
    cursor: pointer;
    font-size: 13px;
    font-weight: bold;
    padding: 6px 4px;
    user-select: none;
    border-radius: 3px;
    color: var(--text-muted, #c0c0c0);
}

.palette-group > summary:hover {
    color: var(--accent, #90d0ff);
}

.palette-group[open] > summary {
    margin-bottom: 4px;
}

/* Games/Apps launcher cards. Inline styles set the per-card accent in
   `--app-fg`; the stylesheet owns the interactive states so a card lifts to its
   own color on hover/focus. */
.app-card {
    transition: border-color 0.12s ease, background 0.12s ease, transform 0.06s ease;
}

.app-card:hover {
    border-color: var(--app-fg, var(--accent, #8ab4f8));
    background: var(--surface-hover, #24243a);
}

.app-card:active {
    transform: translateY(1px);
}

.app-card:focus-visible {
    outline: 2px solid var(--app-fg, var(--accent, #8ab4f8));
    outline-offset: 2px;
}

/* The User Guide's big cards (`components::card_button`) and icons (`icons::guide_icon`). */
.card-button {
    transition: border-color 0.12s ease, background 0.12s ease, transform 0.06s ease;
}
.card-button:hover {
    border-color: var(--accent, #8ab4f8);
    background: var(--surface-hover, #24243a);
}
.card-button:active {
    transform: translateY(1px);
}
.card-button:focus-visible {
    outline: 2px solid var(--accent, #8ab4f8);
    outline-offset: 2px;
}
.guide-icon {
    display: inline-flex;
    color: var(--accent, #8ab4f8);
}
.guide-icon svg {
    width: 36px;
    height: 36px;
}

.spawn-btn {
    display: block;
    width: 100%;
    margin-bottom: 4px;
    padding: 4px 8px;
    background: var(--surface, #2a2a4e);
    color: var(--text-muted, #c0c0c0);
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    cursor: pointer;
    font-size: 12px;
    text-align: start;
}

.spawn-btn:hover {
    background: var(--surface-hover, #3a3a5e);
}

.active-entry {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 3px 4px;
    font-size: 12px;
    border-radius: 3px;
}

.active-entry:hover {
    background: var(--surface, #2a2a4e);
}

.active-entry span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
}

.active-title {
    cursor: pointer;
}

.active-title:hover {
    color: var(--accent, #90d0ff);
}

.close-small {
    background: none;
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    color: var(--text-dim, #888);
    cursor: pointer;
    padding: 0 4px;
    font-size: 11px;
    margin-inline-start: 4px;
    flex-shrink: 0;
}

.close-small:hover {
    background: var(--surface-hover, #3a3a5e);
    color: var(--text, #e0e0e0);
}

.window-area {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 4px;
    overflow-y: auto;
    min-height: 0; /* allow flex child to shrink and scroll */
}

/* ── Window arrangement (`crate::windowing_mode`) ───────────────────────────
   ⭐ **TWO AXES, two attributes.** `data-layout` is what the window area does
   with its children (`scroll` | `solo` | `parcel`); `data-bar` is where the
   shell's furniture is (`side` | `task`). Both are written on the root, the
   host, the window area and the taskbar by the renderer's reconcile, beside
   the per-section class it computes.

   This used to be ONE attribute carrying both facts at once, and the
   duplication was all here: seven selector groups each named the desktop mode
   and the tiled mode together, because the rule was really about the BAR and
   had nothing to do with the layout. Splitting the axes turned all seven into
   single rules — see DESIGN-2026-10-26-b §4.3. ⚠ **If you find yourself
   writing a doubled selector again, you are looking at a third axis.**

   ⚠ The old attribute's name is deliberately not written anywhere in this
   file: `every_axis_key_is_selected_on_by_the_stylesheet` greps this source
   for it and fails if it reappears, because a leftover rule keyed to it would
   be dead CSS that reads as live.

   NOTHING here reparents a section: a window's element is created once and
   only ever reclassed, because rebuilding or moving it would reload the
   Games/Apps sandboxed iframe and restart a running app.

   `data-layout="scroll"` needs no rules — it IS `.window-area` above. */

/* A window hidden because another one is current (desktop mode). `display:none`
   and NOT removal: the element keeps its document, so a minimized app is still
   loaded.

   ⛔ MEASURED 2026-11-01 (G7/W7, 25 runs, two engines) — this used to claim
   "timers and rAF are throttled, so a minimized VM pauses", and that was wrong
   in both halves. Timers run at FULL RATE while hidden (so a timer-driven app,
   which is what the v86 VMs are, does not pause); rAF does not throttle, it
   STOPS. ⚠ Do NOT "fix" it by keeping the window rendered offscreen — measured,
   that buys 1 Hz on Firefox and 0 on Chrome, and charges paint for every hidden
   window. Numbers, the Chrome intermittency and the open decision:
   REFERENCE-WINDOW-PLACEMENT G7 · B-53 · tools/e2e/throttle-probe. */
.window.hidden {
    display: none;
}
/* A window takes focus when it is SHOWN (Alt+], a taskbar verb) or clicked on
   its blank space (`tabindex="-1"`). The ring only for the keyboard, inset so
   a slot's edge does not clip it. */
section.window:focus { outline: none; }
section.window:focus-visible { outline: 2px solid var(--accent, #7aa2f7); outline-offset: -2px; }

/* ⭐ A taskbar shell goes EDGE TO EDGE. `#dom-layer` is a rounded, bordered
   card inset 4px (index.html) — right for a scrolling panel, wrong for a
   desktop, where it reads as a taskbar floating inside a frame instead of
   sitting on the bottom edge.

   ⇒ **The BAR axis, not the layout**: it is the bar that has to reach the
   screen edge, whatever the window area is doing above it.

   `:host(...)` styles the shadow HOST from inside the shadow tree, so this
   stays in one file instead of becoming a third uncompiled index.html contract.
   ⚠ `!important` is required and is not laziness: for the host element the
   OUTER document's rules win over `:host` rules, and index.html's `#dom-layer`
   is an ID selector. This is the documented way to override it. */
:host([data-bar="task"]) {
    inset: 0 !important;
    border: none !important;
    border-radius: 0 !important;
}

/* ⭐ THE SHELL STACKS. `.window-manager` is a flex ROW by default (the palette
   is a left sidebar, the window area fills the rest) — so this has to be on the
   ROOT, not just on the window area. Getting it wrong put the taskbar down the
   right-hand edge as a column and left the palette a permanent sidebar, which
   is not a desktop. Bar axis again: a bottom bar needs a column. */
.window-manager[data-bar="task"] {
    flex-direction: column;
}

/* ⭐⭐ THE SIDE MENU BECOMES THE START BUTTON. With a taskbar the palette stops
   being a sidebar entirely: it is hidden, and the taskbar's start button
   (`.tb-start`, which flips the same `shell_open` the mobile `☰ Menu` toggle
   uses) reveals it as a popup anchored above the taskbar. One menu, reached a
   different way — not a second menu beside the first. */
.window-manager[data-bar="task"] > .command-palette {
    display: none;
}

.window-manager[data-bar="task"][data-menu-open] > .command-palette {
    display: block;
    position: absolute;
    inset-inline-start: 0;
    bottom: var(--taskbar-h, 34px);
    width: 260px;
    max-width: 90vw;
    /* Tall enough to be a menu, short enough to leave the desktop visible. */
    max-height: min(70%, calc(100% - var(--taskbar-h, 34px)));
    overflow-y: auto;
    z-index: 500;
    border: 1px solid var(--border-strong, #444);
    border-inline-start: none;
    border-bottom: none;
    border-start-end-radius: 6px;
    background: var(--surface, #2a2a4e);
    box-shadow: 0 -8px 32px rgba(0, 0, 0, 0.55);
}

/* The start menu does not need an Open Windows list — the taskbar IS that list.
   Hiding it keeps one answer to "what is open" on screen instead of two. */
.window-manager[data-bar="task"] .palette-windows {
    display: none;
}

/* ── The scrolling ROW (`Layout::Row`) ───────────────────────────────────────
   ⭐ `Layout::Scroll` on the other axis, and the stylesheet says so: one
   `flex-direction`, and the overflow moves from y to x. The operator asked for
   it beside the column, and it is what a wide screen wants — niri/PaperWM's
   answer to *there is no room*, which is to let the row run off the edge rather
   than make every window narrower (DESIGN-2026-10-26-b §1.1).

   ⚠ `--row-w` is a width, not a fraction: a window that is a share of the
   viewport gets unreadable as you open more of them, which is the thing this
   layout exists not to do. It stops at 85% so a narrow-but-not-mobile window
   still shows that there is something beside it. */
.window-area[data-layout="row"] {
    flex-direction: row;
    overflow-x: auto;
    overflow-y: hidden;
    --row-w: 560px;
}

.window-area[data-layout="row"] > .window {
    /* ⚠⚠ **`flex-basis: auto` + a `width`, NOT `flex: 0 0 <width>`** — and the
       difference is the whole of the row's grip. A basis in the shorthand is a
       used value the reconcile's inline `width` cannot override, so a dragged
       width would be written and have no effect. With `auto` the basis IS the
       width property, so `style.width = "720px"` wins over this line the same
       way a remembered height wins in the column. */
    flex: 0 0 auto;
    width: min(var(--row-w, 560px), 85%);
    /* ⚠ `!important` for the same reason `solo` needs it: the reconcile writes
       a remembered COLUMN height inline, and here the window's height is the
       surface's. `min-height: 0` so the flex row can stretch it down rather
       than the 200px floor winning. */
    height: auto !important;
    min-height: 0;
    /* The containing block for the width grip, which is an overlay on the
       trailing edge. ⚠ Scoped to this layout: `position` on every window would
       re-anchor any absolutely-positioned descendant in every layout, and a
       window is already a containing block in `parcel` (its rect is inline),
       so this is the same condition one layout over rather than a new one.
       The padding is the strip the grip lives in — so it never covers content,
       or 9px of an app's iframe. */
    position: relative;
    padding-inline-end: 9px;
}

/* ── Where a new window appears (`crate::window_order`) ─────────────────────
   ⭐⭐ **The one preference, on the one surface whose order is CSS's to give.**
   The taskbar, the Open Windows list, an arrangement's tiles and the automatic
   fill are all built from `window_order::present` in Rust; the two SCROLLING
   layouts are different — their order is the window area's flex direction, and
   the sections are in the DOM newest-first because `update_window_sections`
   *prepends* a new one. So `first` (the default) is what the DOM already is and
   needs no rule, and `last` is one declaration per scrolling layout.

   ⚠⚠ **A reversal, and NOT a reorder, for a load-bearing reason.** Moving a
   `<section>` in the DOM to re-sequence the column would reparent the window's
   `<iframe>` — and a reparented iframe RELOADS, which throws away the document
   inside it. That is an app losing its state (a running VM, an unsaved editor)
   because somebody changed a list order, and it is the same property as
   `MODEL-BROWSER-WASM-RUNTIME`'s rule that nothing a mode switch does may
   reparent a window. Flex reversal is painted, not structural: the DOM is
   untouched, so every iframe keeps running. The desktop probe asserts exactly
   that — *not one section moved in the DOM* — because it is the only instrument
   that can tell a reversal from a reorder.

   ⚠ Nothing reads `.window-area`'s own `scrollTop` (the scroll-preserve helpers
   are scoped to `[data-scroll-key]` scrollers INSIDE a window), which is what
   makes `column-reverse` safe here — a reversed flex container puts the scroll
   origin at the flow start, i.e. the visual bottom, which is exactly where the
   newest window now is.

   ⚠ The other two layouts are deliberately absent: `solo` shows one window and
   `parcel` positions every window from its slot rectangle, so neither has a
   flow order for this to reverse. */
.window-area[data-layout="scroll"][data-neworder="last"] {
    flex-direction: column-reverse;
}

.window-area[data-layout="row"][data-neworder="last"] {
    flex-direction: row-reverse;
}

/* Solo: the current window fills the surface above the taskbar. The window
   area stops scrolling (there is only ever one window in it) and the window
   stops being a bordered card in a column. */
.window-area[data-layout="solo"] {
    overflow: hidden;
    padding: 0;
    gap: 0;
}

.window-area[data-layout="solo"] > .window {
    flex: 1;
    min-height: 0;
    height: auto !important;   /* a remembered column height is not a surface */
    border: none;
    border-radius: 0;
}

/* ⭐⭐ **WHICH GRIP A LAYOUT HAS, and it is now a positive list.**
   A window has one adjustable dimension and the layout decides which:
   the scrolling column gives it the surface's width, so the person chooses the
   HEIGHT; the scrolling row gives it the surface's height, so the person
   chooses the WIDTH. In `solo` and `parcel` the whole box is computed (by the
   surface, by the slot) and neither grip has anything to resize.

   ⭐ The row's grip is the operator's ask — *"on the scrolling rows we don't
   have the horizontal adjustable bars; in columns we have the vertical
   adjustable bars"* — and it is the same control on the other axis, which is
   why it is the same element with a `data-axis` (`crate::dom::build_size_grip`)
   rather than a second kind of handle.

   ⚠ **Default OFF, switched on per layout**, which is the opposite of what
   shipped: a `:not(...)` list hides the grips a layout should not have, and a
   FIFTH layout then inherits whichever grips happen not to be excluded. A
   positive list makes a new layout say what it wants.

   ⚠ `:not(.maximized)` is load-bearing: a maximized window's box is the
   viewport, so the grip would drag a number nothing applies — and these
   selectors are deeper than `.window.maximized .win-grip`, so they would
   otherwise win. */
.win-grip {
    display: none;
}

.window-area[data-layout="scroll"] .window:not(.maximized) .win-grip[data-axis="y"] {
    display: flex;
}

.window-area[data-layout="row"] .window:not(.maximized) .win-grip[data-axis="x"] {
    display: flex;
}

/* ── Tiled (`crate::tiling`) ─────────────────────────────────────────────────
   ⭐ **The positioning context, and the ONLY thing the stylesheet contributes
   to the layout.** Each tile's rectangle is four inline `calc()` percentages
   written by the renderer's per-frame reconcile — percentages so the whole
   arrangement re-resolves on a viewport resize with no measurement in Rust and
   no resize listener at all. This rule is what those percentages are a
   percentage OF.

   ⚠ `position: relative` is load-bearing: without it the tiles resolve against
   `#dom-layer` (the nearest positioned ancestor) and every one of them is
   offset by the taskbar's height, so the bottom row lands under the bar. */
.window-area[data-layout="parcel"] {
    position: relative;
    overflow: hidden;
    padding: 0;
    gap: 0;
}

/* A tile is not a flex item — the inline rect places it. `min-height` has to
   go: `.window`'s 200px floor is taller than a third of a 600px surface, and
   it would silently win over the computed height and overflow the row. */
.window-area[data-layout="parcel"] > .window {
    min-height: 0;
    margin: 0;
    /* ⚠⚠ **A tile clips at its own edge.** The backstop for the header
       containment rules (`.window header`): a tile narrower than its own
       control cluster has nothing left to shrink, and WITHOUT this the buttons
       simply paint outside the box — over the window to its right, which is
       what the operator saw. Clipped is a legible failure; spilling into a
       neighbour is not.

       ⚠ Scoped to the parcel layout deliberately. In the scrolling column a
       window is the full width of the surface (nothing to spill onto) and
       clipping there could cut off a popover that legitimately overhangs. */
    overflow: hidden;
}

/* ⭐ The focused slot — where the next window will go, and what the ⊞ arrows
   act on. An INSET ring, not a border: a border would change the tile's box
   and nudge the window inside it by 2px every time the focus moved.
   ⛔ Not on a MAXIMIZED window: maximize is CSS on this same section
   (`position:fixed; inset:0`), so the ring followed it to the screen's edge and
   framed a full-screen app (B-241).
   ⭐ **Only while ARRANGING** (`B-249`): a ⊞ control under the pointer or the
   keyboard, or a divider being dragged. Always on, it read as a highlight
   nobody could explain (the operator could not tell what the ring around the
   window meant) — it is about the arrangement, so it shows during one. */
.window-area[data-layout="parcel"]:is(:has(.split-strip:hover, .split-strip:focus-within), .divider-drag) > .window[data-slot-focus]:not(.maximized) {
    outline: 2px solid var(--accent, #90d0ff);
    outline-offset: -2px;
}

/* ── An EMPTY SLOT (`crate::desk`) ───────────────────────────────────────────
   ⭐ A place that exists with nothing in it — the thing i3's model cannot hold
   and KWin's cannot fill (DESIGN-2026-10-26-b §1.2–§1.4). Placed by the same
   `calc()` percentages a tile gets, from the same function, so an empty slot
   and an occupied one can never disagree about where the boundary is.

   Dashed, dim, and NOT a card: it must read as absence with an invitation, not
   as a window that failed to load. */
.slot-empty {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px dashed var(--border, #3a3a5e);
    border-radius: 6px;
    background: color-mix(in srgb, var(--surface, #2a2a4e) 25%, transparent);
}

.slot-empty[data-slot-focus] {
    border-color: var(--accent, #90d0ff);
    border-style: solid;
}

/* Spacing from the 4·8·12·16·24 scale (S1), tight within the group. */
.slot-empty-inner {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 12px;
    /* A slot can be a sliver. Nothing in here may overflow its own tile and
       paint over a neighbouring window. */
    max-width: 100%;
    max-height: 100%;
    overflow: hidden;
}

.slot-empty-label {
    font-size: 12.5px;
    color: var(--text-dim, #888);
    font-family: var(--font-ui, system-ui, sans-serif);
}

/* ⭐ Remove-the-slot, in the corner every other box on this surface is
   dismissed from — the operator's own correction, and right on the merits: a
   destructive button stacked under the primary one competed with it for the
   same glance. Same `×` as a window's close button, a different subject, and
   the two are never on one box (an empty slot has no window in it).

   ⚠⚠ **The BOX is the same box, and that is a second correction**: *"you made
   the remove slot a different format than the X — it's like a smaller X, it's
   not the same inset."* Correct, and it was worse than cosmetic: two glyphs
   that mean *dismiss this* at two sizes, two paddings and two insets read as
   two different controls. So the metrics below are the window close button's
   (`.window header .close`, 26×22 centred with a real border) and the offset is
   the window header's own padding (4px 8px), which is what puts the two `×`
   marks at the same place on their boxes.

   ⚠ Change one of these two rules and you have to change the other; there is
   no shared selector, because the subjects are unrelated (a slot is not a
   window) and the e2e asserts both independently. */
.slot-close {
    position: absolute;
    top: 4px;
    inset-inline-end: 8px;
    background: none;
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    color: var(--text-dim, #888);
    cursor: pointer;
    width: 26px;
    height: 22px;
    padding: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    line-height: 1;
    font-family: var(--font-ui, system-ui, sans-serif);
}

.slot-close:hover,
.slot-close:focus-visible {
    color: var(--text, #e0e0e0);
    background: var(--surface-hover, #3a3a5e);
}

/* ── A RESIZE HANDLE on a boundary (`crate::parcel::Boundary`) ───────────────
   ⭐ `DESIGN-2026-10-26-b` §5.4, and the operator's loudest complaint about the
   first version: *"our split panels have no mechanism to move them around …
   you're just parceling up equal share. No, you want to adjust them."*

   ⚠ **Invisible until you go near it, and always grabbable.** The visible gap
   between two tiles is 4 px; the handle is 10 px centred on the line, so it
   overlaps 3 px into each neighbour. That overlap is why it is transparent
   until hovered — a visible 10 px bar would read as a border that moved.

   ⚠ **`z-index` is load-bearing, and the reason is the OVERLAP — measured,
   both ways.** Removing it changes nothing on its own (handles are appended
   after the tiles, and between positioned siblings with `z-index: auto` the
   later one paints over the earlier) — so the first version of this comment
   was wrong about the mechanism. What it actually defends is the moment a tile
   acquires a stacking value of its own, which `.window.maximized` is one rule
   away from: give a tile `z-index: 99` and the probe reports
   `hits: [false, true, false]` on every boundary. The middle `true` is the
   4 px gap, where no tile paints; the two `false`s are the 3 px that overlap
   each neighbour — i.e. the handle silently shrinks from a 10 px target to a
   4 px one, which is a drag that works for a mouse and not for a finger. It
   stays BELOW the taskbar's 501. */
.slot-divider {
    z-index: 60;
    background: transparent;
    border-radius: 3px;
    /* The pill below is the whole visual; the box itself stays transparent
       because it overlaps 3px into each neighbour. */
    display: flex;
    align-items: center;
    justify-content: center;
    touch-action: none;
    /* No transition: a handle that eases into place lags the pointer that is
       dragging it, which reads as the drag being laggy. */
}

.slot-divider[data-axis="x"] {
    cursor: col-resize;
}

.slot-divider[data-axis="y"] {
    cursor: row-resize;
}

.slot-divider:hover,
.slot-divider:focus-visible {
    outline: none;
}

/* ⚠ **A divider drag has its OWN shield class, and must not reuse the window
   grip's.** The renderer strips `grip-drag` on every frame where no *window
   grip* is held (`render`), and a divider drag repaints on every pointer move
   — so borrowing that class would drop the shield on the first move of every
   drag. One class per gesture, each with the frame-level sweep that matches it.

   What the shield buys is the measured Chromium behaviour the window grip
   already paid for: no iframe in the area takes the pointer, so a drag that
   crosses a running app keeps reporting to the handle. */
.window-area.divider-drag iframe {
    pointer-events: none;
}

.window-area.divider-drag[data-drag-axis="x"] {
    cursor: col-resize;
}

.window-area.divider-drag[data-drag-axis="y"] {
    cursor: row-resize;
}

/* Every handle shows while one is held, so the one you are dragging does not
   vanish when the pointer leaves its 10 px, and the others say what else can
   move. ⚠ The PILL lights up, not the whole bar — see the shared block below. */
.window-area.divider-drag .slot-divider::after {
    background: color-mix(in srgb, var(--accent, #90d0ff) 60%, transparent);
}

/* …and the one actually held stays the brightest of them. ⚠ It needs its own
   rule because the selector above is three classes deep and would otherwise
   outrank the shared `:hover` colour. */
.window-area.divider-drag .slot-divider:hover::after {
    background: var(--accent, #90d0ff);
}

/* ── ⭐⭐ ONE RESIZE HANDLE, TWO SUBJECTS ────────────────────────────────────
   **A window's height grip and a boundary's handle are the same control and
   now look like it.** They did not, and the operator read the difference off
   the screen correctly: the two resize bars had two different styles; the
   boundary handle highlighted its whole bar where the column grip shows a
   small highlight in the middle, and the grip's style was the right one,
   which the later rewrite made worse.

   Right on the merits and right about the cause: the grip shipped first with a
   centred pill (dim, accent on hover), the boundary handle was written later
   and filled its whole 10px box with `--accent`. Two visual languages for one
   verb — *drag this to move an edge* — taught twice, in one app, one of them
   shouting.

   ⇒ **This is `REFERENCE-UI-DESIGN` S8 outside a window's content**: *a
   recurring affordance is a shared primitive, not a per-window invention — any
   interaction that appears in more than one place has ONE implementation.* S8's
   own examples are atoms in `dom/components.rs`; these two are chrome rather
   than content, so there is nowhere to put a shared atom — which is precisely
   how they drifted. The standard still applies; the enforcement point just has
   to be the stylesheet instead.

   ⇒ The pill is the language. **Both selectors are on this rule on purpose**:
   there is no shared class because the HOSTS are unrelated (a window is not a
   boundary, they live in different layers and are built by different
   functions), so a single declaration naming both is the only enforcement
   point there is — and `one_resize_language_for_both_handles` reads this
   source and fails if either one leaves.

   ⚠ What stays different is only the BOX, because the boxes really are
   different: the grip is a 9px strip of window chrome with a border and a
   surface (it is part of the window), the boundary handle is a transparent
   10px overlay in the gap between two tiles (it is part of neither). */
.win-grip::after,
.slot-divider::after {
    content: "";
    border-radius: 2px;
    background: var(--border-strong, #444);
    /* The short side; the long one is per-axis below. */
    flex: 0 0 auto;
}

.win-grip:hover::after,
.win-grip:focus-visible::after,
.slot-divider:hover::after,
.slot-divider:focus-visible::after {
    background: var(--accent, #90d0ff);
}

/* 36 × 3 is the grip's, and the one a person already knows.
   ⭐⭐ **ONE AXIS VOCABULARY, and both handles are in it**: `data-axis="y"`
   moves an edge up and down (so its pill lies flat), `data-axis="x"` moves one
   left and right (so its pill stands up). A window's height grip is `y` and a
   row's width grip is `x`, exactly as a boundary's handles are — which is why
   there are two selectors per rule here and not four. */
.win-grip[data-axis="y"]::after,
.slot-divider[data-axis="y"]::after {
    width: 36px;
    height: 3px;
    max-width: 100%;
}

.win-grip[data-axis="x"]::after,
.slot-divider[data-axis="x"]::after {
    width: 3px;
    height: 36px;
    /* A sliver of a tile cannot host a 36px pill: cap it at the line's own
       length so the handle never advertises more than it covers. */
    max-height: 100%;
}

/* A finger's pill, for both hosts in one place — the point of the shared
   block. (The grip's BOX also grows on a coarse pointer; that is in its own
   rule, because the box is the part that differs.) */
@media (pointer: coarse) {
    .win-grip[data-axis="y"]::after,
    .slot-divider[data-axis="y"]::after {
        width: 48px;
        height: 4px;
    }
    .win-grip[data-axis="x"]::after,
    .slot-divider[data-axis="x"]::after {
        width: 4px;
        height: 48px;
    }
}

/* ── The split strip `⊞ ← ↑ ↓ →` ─────────────────────────────────────────────
   ⚠ The reveal is CSS ONLY — `:hover` and `:focus-within`, so there is no
   open/closed state in Rust to persist, reconcile, or leave stuck open after a
   rebuild that landed mid-click. `:focus-within` is what makes it reachable by
   keyboard and on a touch screen, where there is no hover. */
.split-strip {
    display: none;   /* shown by the parcel layout only, below */
    align-items: center;
    gap: 2px;
    /* The positioning context for the arrows, which are an OVERLAY — see
       `.split-arrows`. */
    position: relative;
    flex: 0 0 auto;
}

.window-area[data-layout="parcel"] .split-strip,
.slot-empty .split-strip {
    display: inline-flex;
}

.split-toggle,
.split-arrow {
    background: none;
    border: 1px solid transparent;
    border-radius: 3px;
    color: var(--text-dim, #888);
    cursor: pointer;
    font-size: 13px;
    line-height: 1;
    padding: 2px 4px;
    font-family: var(--font-ui, system-ui, sans-serif);
    /* ⚠ A real target, not a glyph's worth of box. 22px is the height of the
       header's other buttons (`.winctl`, `.close`), so the row reads as one
       cluster — and an arrow you have to aim at is an arrow you miss, which is
       half of the operator's *"the panel hover is impossible to click"*. */
    min-width: 22px;
    height: 22px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
}

.split-toggle:hover,
.split-arrow:hover {
    color: var(--text, #e0e0e0);
    border-color: var(--border-strong, #444);
    background: var(--surface, #2a2a4e);
}

/* The four arrows are collapsed until the strip is hovered or focused.
   ⭐ **And when they appear they OVERLAY the title, they do not push.** Four
   buttons is ~90px of new width, and in a narrow tile that width can only come
   out of the header's right edge — which is the escape the containment rules
   above exist to stop, arriving on a hover instead of on a resize. Absolute
   positioning makes revealing them cost the cluster nothing: they open leftward
   over the title (`inset-inline-end: 100%`), which is dead space in exactly the
   moment somebody is reaching for the splitter.

   ⚠ Hence the opaque background and the border: they are painted over live
   text, so without a surface behind them the glyphs collide with the title.

   ⛔⛔ **`inset-inline-end` IS `100%` AND MUST STAY FLUSH. It was
   `calc(100% + 2px)`, and those two pixels made the whole feature
   unreachable with a mouse** — the operator's report, and the worst defect in
   this increment: the panel could not be clicked, because crossing the small
   gap between the toggle and the panel made it disappear unless the pointer
   somehow jumped the gap.

   Exactly right, and the mechanism is that `:hover` follows the DOM, not the
   screen: the arrows are a DESCENDANT of the strip, so hovering one keeps
   `.split-strip:hover` true — but the 2px between the toggle's box and the
   panel's box belongs to NEITHER element. The pointer crossing it hovers the
   header, the strip un-hovers, `display: none` applies, and the panel is gone
   before the pointer arrives. A gap in a hover-revealed overlay is not a
   spacing decision, it is a hole in the control. Any air between the two has
   to come out of `padding` INSIDE one of them. */
.split-arrows {
    display: none;
    gap: 2px;
    position: absolute;
    inset-inline-end: 100%;
    top: 50%;
    transform: translateY(-50%);
    padding: 1px 2px;
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    background: var(--surface, #2a2a4e);
    /* Above the header's own text; far below the taskbar's 501 and the
       divider layer's 60 (a window header is not in that stacking contest). */
    z-index: 5;
}

.split-strip:hover .split-arrows,
.split-strip:focus-within .split-arrows {
    display: inline-flex;
}

/* ⚠ **In an EMPTY slot the arrows stay in flow**, and the reason is the
   opposite of the one above: there is no title to overlay and nothing to push
   out of place (the strip sits in a centred column with nothing beside it), and
   `.slot-empty-inner` clips its overflow — so an overlay opening leftward out
   of that column would be cut off by its own container. Same control, two
   hosts, and the host decides. */
.slot-empty .split-arrows {
    position: static;
    transform: none;
    border: none;
    background: none;
    padding: 0;
}

/* The taskbar. A third sibling of the palette and the window area, present in
   every mode and shown only where it is wanted — so a mode switch is never a
   structural change to the tree the window sections live in.

   ⚠ Its height is a CSS variable because the start-menu popup above anchors to
   it. A content-sized taskbar would need measuring in Rust to place the popup;
   a fixed row is what a taskbar is anyway. */
.taskbar {
    display: none;
}

.taskbar[data-bar="task"] {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: 0 0 var(--taskbar-h, 34px);
    height: var(--taskbar-h, 34px);
    box-sizing: border-box;
    width: 100%;
    padding: 3px 4px;
    border-top: 1px solid var(--border-strong, #444);
    background: var(--surface-header, #1e1e3e);
    /* ⚠ **The BAR does not scroll; its window list does** (`.tb-list` below).
       This was `overflow-x: auto` on the bar itself, and the operator found
       what that costs: *"there's also an overflow issue if I add a lot of
       windows."* With the bar scrolling, enough windows push `Start` off one
       end and the arrangement / `Reset layout` button off the other — so the
       one control that undoes a layout you are lost in becomes reachable only
       by scrolling a 34 px strip sideways. Both ends are now pinned. */
    overflow: hidden;
    /* Above the start-menu popup, so the popup tucks under the bar it grew
       from rather than covering it. */
    position: relative;
    z-index: 501;
}

.tb-start {
    flex: 0 0 auto;
    font-weight: 600;
    padding: 4px 12px;
    cursor: pointer;
    color: var(--text, #e0e0e0);
    background: var(--surface, #2a2a4e);
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
}

.tb-start:hover,
.tb-start[data-open] {
    background: var(--surface-hover, #3a3a5e);
    border-color: var(--accent, #90d0ff);
}

/* The window list takes whatever room is left and scrolls inside it, so the
   buttons at either end of the bar are always where they were. `min-width: 0`
   is what lets a flex item shrink below its content at all — without it the
   list refuses to get smaller and pushes the trailing control out of the bar,
   which is the defect this rule exists to stop. */
.tb-list {
    display: flex;
    gap: 4px;
    flex: 1 1 auto;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: thin;
}

.tb-win {
    flex: 0 1 auto;
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 4px 10px;
    cursor: pointer;
    color: var(--text-dim, #a0a0b0);
    background: transparent;
    border: 1px solid var(--border, #333);
    border-radius: 3px;
}

.tb-win:hover {
    color: var(--text, #e0e0e0);
    background: var(--surface-hover, #3a3a5e);
}

/* The arrangement cycler, at the trailing end of the bar in tiled mode.
   `margin-inline-start: auto` pushes it away from the window list — it is a
   control over the whole surface, not another window button, and sitting flush
   against them read as one. */
.tb-tile {
    flex: 0 0 auto;
    margin-inline-start: auto;
    padding: 4px 10px;
    cursor: pointer;
    white-space: nowrap;
    color: var(--text-dim, #a0a0b0);
    background: transparent;
    border: 1px solid var(--border, #333);
    border-radius: 3px;
}

.tb-tile:hover {
    color: var(--text, #e0e0e0);
    background: var(--surface-hover, #3a3a5e);
    border-color: var(--accent, #90d0ff);
}

/* ⭐⭐ **THE DESK STRIP** — `1 2 3 +`, the surface's own row of places, shown
   only where desks exist (`data-overflow="desk"`, i.e. the Desks mode). It sits
   between the window list and the arrangement button, and `flex: 0 0 auto`
   keeps it pinned: only `.tb-list` scrolls, which is the rule the operator's
   overflow report earned — a scrolling BAR pushes the control that undoes a
   layout off the end.

   ⚠ There is no `[data-overflow="park"]` rule, and that is the default: one
   desk, no strip, nothing to select on. */
.tb-desks {
    display: none;
}

.taskbar[data-overflow="desk"] .tb-desks {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: 3px;
    margin-inline-start: 8px;
    padding-inline-start: 8px;
    border-inline-start: 1px solid var(--border, #333);
}

.tb-desk {
    min-width: 24px;
    padding: 4px 7px;
    cursor: pointer;
    color: var(--text-dim, #a0a0b0);
    background: transparent;
    border: 1px solid var(--border, #333);
    border-radius: 3px;
    font-variant-numeric: tabular-nums;
}

.tb-desk:hover {
    color: var(--text, #e0e0e0);
    background: var(--surface-hover, #3a3a5e);
    border-color: var(--accent, #90d0ff);
}

/* The desk you are ON, in the same vocabulary a current window button uses —
   one surface, one way of saying *this is where you are*. */
.tb-desk[data-current] {
    color: var(--text, #e0e0e0);
    background: var(--surface, #2a2a4e);
    border-color: var(--accent, #90d0ff);
    border-bottom-width: 2px;
}

/* An EMPTY desk — a place that exists with nothing on it, which is the same
   fact an empty slot states and gets the same dashed border for it. A desk you
   kept stays like this; one that overflow created does not survive emptying. */
.tb-desk[data-vacant] {
    border-style: dashed;
    opacity: 0.75;
}

/* The current window reads as pressed, the way a taskbar button does. */
.tb-win[data-current] {
    color: var(--text, #e0e0e0);
    background: var(--surface, #2a2a4e);
    border-color: var(--accent, #90d0ff);
    border-bottom-width: 2px;
}

/* ⭐ A PARKED window: open, running, and nowhere on screen. It must not look
   like a window you can see — a bar that draws them identically is a bar that
   lies about the surface. Dimmed and dashed, which is the same vocabulary the
   empty slot uses for "not here yet". */
.tb-win[data-parked] {
    opacity: 0.6;
    border-style: dashed;
    font-style: italic;
}

/* ⭐ …and a window that is off screen because it is **on another desk** says
   WHICH, as a superscript on its own button. Same dimming (it is not on this
   surface either way), different reason — and a tooltip that said *waiting*
   about a window sitting on desk 3 would be a small lie that makes the bar
   unlearnable. */
.tb-win[data-desk]::after {
    content: attr(data-desk);
    font-size: 9px;
    vertical-align: super;
    margin-inline-start: 3px;
    color: var(--accent, #90d0ff);
    font-style: normal;
}

/* Individual window sections */
.window {
    border: 1px solid var(--border, #333);
    border-radius: 4px;
    display: flex;
    flex-direction: column;
    min-height: 200px;
    flex-shrink: 0;
    /* A remembered height is the window's whole outer height: measured with
       offsetHeight, written back as style.height. Content-box would add the
       border on every drag, and a window would creep taller each time. */
    box-sizing: border-box;
}

/* Maximized window surface (reframe §4-B). One-deep: at most one window
   carries `.maximized` at a time. `position: fixed` promotes it to the WHOLE
   viewport — covering the status bar too, the same full-screen surface the
   site overlay gets — rather than growing inside the bordered window panel.
   (fixed escapes #dom-layer's absolute/overflow nesting: none of its
   ancestors establish a containing block for fixed positioning.) The window
   renders via its normal path; only its framing changes. Minimize removes
   the class. */
.window.maximized {
    position: fixed;
    inset: 0;
    z-index: 9999;
    min-height: 0;
    border-radius: 0;
    background: var(--surface-max, #14141c);
}

/* A window with a height of its own (`crate::window_size`): the content fills
   that height and scrolls inside it, and no content's floor may push the
   window past it — the Apps player's 560 px stage floor is the one that
   matters, since that floor is what drew a VM small in a tall window. */
.window.sized {
    min-height: 0;
}

.window.sized .window-content > * {
    min-height: 0;
}

.window.sized .gm-stage-area {
    min-height: 0 !important;
}

/* The maximized surface is the viewport, whatever height the window was given. */
.window.maximized {
    height: auto !important;
}

/* A window that accepts dropped files, while a drag is over it (File Manager). */
[data-drop-over] {
    outline: 2px dashed var(--accent, #90d0ff);
    outline-offset: -4px;
}

/* The resize grip. Thin on a mouse, a finger's width on a touch screen;
   `touch-action: none` so a drag on it resizes the window instead of scrolling
   the page.
   ⚠ `display` is NOT set here — which grip a layout shows is the positive list
   further up, and a `display` in this block would defeat it. */
.win-grip {
    flex: 0 0 auto;
    touch-action: none;
    align-items: center;
    justify-content: center;
    background: var(--surface-header, #1e1e3e);
}

/* The HEIGHT grip: a strip of chrome along the bottom edge, in the flow (it is
   the window's last child, so it takes 9px of the window's own height). */
.win-grip[data-axis="y"] {
    height: 9px;
    cursor: ns-resize;
    border-top: 1px solid var(--border, #333);
    border-radius: 0 0 4px 4px;
}

/* The WIDTH grip: the same strip stood on its end, down the trailing edge.
   ⚠ **An overlay, not a flex child** — `.window` is a flex COLUMN, so a child
   can only ever be a full-width row. The row layout's `padding-inline-end`
   reserves exactly this strip, so the overlay never sits over content. */
.win-grip[data-axis="x"] {
    position: absolute;
    inset-block: 0;
    inset-inline-end: 0;
    width: 9px;
    cursor: ew-resize;
    border-inline-start: 1px solid var(--border, #333);
    border-radius: 0 4px 4px 0;
}

@media (pointer: coarse) {
    .win-grip[data-axis="x"] {
        width: 18px;
    }
}

/* ⚠ The pill, its hover colour and its coarse-pointer size are in the SHARED
   block (`.win-grip::after, .slot-divider::after`) — a boundary handle is the
   same control on a different host, and one declaration is what keeps them from
   drifting apart again. Only the box is here. */
.win-grip:focus-visible {
    outline: 1px solid var(--accent, #90d0ff);
    outline-offset: -1px;
}

@media (pointer: coarse) {
    .win-grip[data-axis="y"] {
        height: 18px;
    }
    /* …and the strip the overlay lives in grows with it, or the grip starts
       covering content on exactly the devices where that is worst. */
    .window-area[data-layout="row"] > .window {
        padding-inline-end: 18px;
    }
}

/* While a grip is dragged (`build_size_grip`): no iframe in the window area
   takes the pointer, so a drag that crosses a running app stays with the grip
   (Chromium routes a move over a cross-process iframe to that iframe until
   capture is applied), and the cursor stays a resize cursor everywhere. */
.window-area.grip-drag iframe {
    pointer-events: none;
}

/* ⚠ The axis is on the attribute, like the divider shield's: a width drag with
   a `ns-resize` cursor everywhere is the kind of small lie that makes a drag
   feel broken. No attribute means the height grip, which is what every build
   before the row's grip wrote. */
.window-area.grip-drag {
    cursor: ns-resize;
}

.window-area.grip-drag[data-grip-axis="x"] {
    cursor: ew-resize;
}

.window.maximized .win-grip {
    display: none;
}

/* ⚠⚠ **A HEADER CONTAINS ITS CONTROLS, at every width.** The operator's
   report, and it was the worst defect in the tiled layout: *"if you make a
   window too small all those things flip off the thing into the next window —
   they escape their bounding box."*

   Exactly what happened, and it is a flexbox default rather than a mistake
   anybody made: a flex item's `min-width` is `auto`, so the `<h3>` title and
   the peer badge refuse to shrink below their text, and the only thing left to
   give is the row's own width — so the control cluster was pushed PAST the
   right edge of a tile, where (with no clipping on the section) it painted over
   the neighbouring window's content. Three rules fix it, and all three are
   needed:

     · `min-width: 0` + ellipsis on the TITLE — the one thing here that can
       lose characters without losing a function;
     · `flex: 0 0 auto` on the cluster — the buttons never shrink, because a
       half-width close button is not a smaller control, it is a broken one;
     · `overflow: hidden` on a TILE (below, under the parcel layout) — the
       backstop for a tile narrower than the buttons themselves, so the failure
       is "clipped at my own edge" and never "painted into my neighbour".

   ⚠ The `gap` matters too: without it the title's ellipsis sits flush against
   the first button. */
.window header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 4px 8px;
    background: var(--surface-header, #1e1e3e);
    border-bottom: 1px solid var(--border, #333);
    border-radius: 4px 4px 0 0;
}

.window header h3 {
    margin: 0;
    font-size: 13px;
    color: var(--title-muted, #a0a0c0);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

/* The running-app label and the peer badge are the header's other two text
   items. Same treatment, same reason, and they shrink BEFORE the title does
   (`flex-shrink: 2`): which window this is matters more than which app is
   running in it or which peer it is bound to. */
.window header .win-app,
.window header > span {
    min-width: 0;
    flex-shrink: 2;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

/* Window controls (maximize / restore / close) share one uniform, centered
   box so the differently-shaped glyphs (▢ ❐ ×) read as the same-size buttons —
   the bare "×" otherwise looked smaller — and give a comfortable tap target. */
.window header .close,
.window header .winctl {
    background: none;
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    color: var(--text-dim, #888);
    cursor: pointer;
    width: 26px;
    height: 22px;
    padding: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    line-height: 1;
}

.window header .close:hover,
.window header .winctl:hover {
    background: var(--surface-hover, #3a3a5e);
    color: var(--text, #e0e0e0);
}

/* Grow (`B-240`, `build_grow_button`): default OFF, and on in exactly the layouts
   whose grip has that axis — the grip rules' positive list, so a new layout says
   whether it wants one. Deeper than `.window header .winctl`, which sets
   `display` and would otherwise win the default. */
.window header .winctl.win-grow {
    display: none;
}

.window-area[data-layout="scroll"] .window:not(.maximized) header .winctl.win-grow[data-axis="y"],
.window-area[data-layout="row"] .window:not(.maximized) header .winctl.win-grow[data-axis="x"] {
    display: inline-flex;
}

/* Header right-side control cluster so title stays left, buttons group right.
   `gap` spreads maximize and close apart so they're not easy to mis-tap.
   ⚠ `flex: 0 0 auto` is load-bearing, not a default being restated: it is what
   makes the TITLE give way in a narrow tile instead of the buttons being
   pushed out of the header (see `.window header` above). */
/* Files' *Open with* — the other apps behind *Try another app…* (`B-251`): a
   wrapper that lays out as if absent, until it is `hidden`. */
.fm-open-with-others {
    display: contents;
}

.fm-open-with-others[hidden] {
    display: none;
}

/* The tools slot (`B-249`): the app player's back and actions, in the title bar
   so an app window has ONE bar. Between the labels and the window controls;
   it gives way before the controls do (the controls are `flex: 0 0 auto`), and
   its status line is the first thing to shrink. Empty for every other window. */
.window header .win-tools {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 0 1 auto;
    /* Beside the window controls, not floating mid-bar: `space-between` would
       put the slot in the middle of the free space. */
    margin-inline-start: auto;
}

.window header .win-tools:not(:empty) + .winctls {
    margin-inline-start: 6px;
}

.window header .win-tools:empty {
    display: none;
}

/* Its glyph buttons take the window controls' box, so the row reads as one. */
.window header .win-tools .gm-icon {
    background: none;
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    color: var(--text-dim, #888);
    width: 26px;
    height: 22px;
    padding: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    line-height: 1;
}

.window header .win-tools .gm-icon[hidden] {
    display: none;
}

.window header .win-tools .gm-icon:hover {
    background: var(--surface-hover, #3a3a5e);
    color: var(--text, #e0e0e0);
}

.window header .win-tools .gm-bar-btn:not(.gm-icon) {
    padding: 2px 8px;
    font-size: 12px;
}

.window header .win-tools .gm-bar-actions {
    gap: 6px;
}

.window header .winctls {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-inline-start: auto;
    flex: 0 0 auto;
}

.window-content {
    display: flex;
    flex: 1;
    overflow: auto;
    min-height: 0;
    /* A peer id or a ws:// address is one unbreakable token; on a phone it ran
       past its card (field report 2026-09-15) — in tables and in plain notices
       like "✓ Added ws://…". `break-word` breaks a token that cannot fit its
       line, and leaves nowrap and pre text alone.
       ⛔ NOT `anywhere` (`B-239`): `anywhere` also drops every box's minimum
       width to one character, so a flex or table column next to a fixed one is
       squeezed instead of wrapping — the phone sweep measured a site's prose at
       10–15px wide, a column of single letters. `break-word` breaks the same
       tokens without lending them to the squeeze. An id cell that must break
       inside a table says so itself (`components::td_mono`). */
    overflow-wrap: break-word;
    /* S9: EVERY window is a container, so a window's layout answers the
       window's width — narrow in a phone, and narrow in a column on a laptop —
       and no surface has to become one to get the narrow rules. Safe as a
       containing block: everything positioned inside a window anchors to a
       positioned ancestor inside it already, and this box already clips. */
    container-type: inline-size;
}

/* Every window renders exactly one root wrapper into `.window-content`.
   `.window-content` is a flex row, so `align-items: stretch` already fills
   the child vertically — but with no horizontal grow the child collapses to
   its content width and "sits there" on a wide screen. Grow the single root
   so each window fills the whole panel horizontally (the behaviour Entity
   Tree already got from its explicit `width: 100%`). `min-width: 0` lets
   wide content (monospace scrollback, long rows) scroll instead of forcing
   the panel wider than the window. */
.window-content > * {
    flex: 1 1 auto;
    min-width: 0;
}

.entity-browser {
    display: flex;
    width: 100%;
    height: 100%;
}

/* Tree panel — left sidebar */
.tree-panel {
    width: 220px;
    min-width: 150px;
    overflow-y: auto;
    border-inline-end: 1px solid var(--border, #333);
    padding: 8px;
    flex-shrink: 0;
}

.tree-panel h2 {
    margin: 0 0 8px 0;
    font-size: 16px;
}

.tree-panel footer {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--border, #333);
    font-size: 12px;
    color: var(--text-dim, #888);
}

.selection-source {
    display: block;
    width: 100%;
    margin-bottom: 8px;
    padding: 3px;
    /* A form control like every other <select> — use the shared input
       surface so it themes (light/dark) and matches the standard selects.
       Was a one-off `#1e1e1e` that read dark-on-dark in light mode and
       sat off-palette in dark mode. */
    background: var(--input-bg, #0e0e1e);
    color: var(--text, #e0e0e0);
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    font-size: 12px;
}

.selection-source-label {
    display: block;
    margin-bottom: 2px;
    font-size: 11px;
    color: var(--text-dim, #888);
}

.nav-up {
    display: block;
    margin-bottom: 8px;
    padding: 4px 8px;
    background: var(--surface, #2a2a4e);
    color: var(--text-muted, #c0c0c0);
    border: 1px solid var(--border-strong, #444);
    border-radius: 3px;
    cursor: pointer;
    font-size: 13px;
}

.nav-up:hover {
    background: var(--surface-hover, #3a3a5e);
}

/* Tree rows — flat list, indentation via inline padding-inline-start. */
.tree-row {
    padding: 3px 8px;
    cursor: pointer;
    border-radius: 3px;
    white-space: nowrap;
    display: block;
}

.tree-row:hover {
    background: var(--surface, #2a2a4e);
}

.tree-row[aria-selected="true"] {
    background: var(--selected-bg, #2a4a6e);
    color: var(--accent, #90d0ff);
    font-weight: bold;
}

.tree-toggle {
    color: var(--title-muted, #a0a0c0);
    cursor: pointer;
    user-select: none;
}

.tree-toggle-spacer {
    display: inline-block;
    width: 1.4em;
}

.tree-leaf-count {
    color: var(--text-dim, #888);
    font-size: 0.9em;
}

/* Document panel — center */
.document-panel {
    flex: 1;
    overflow-y: auto;
    padding: 16px;
    min-width: 0;
}

.document-panel h1 {
    margin: 0 0 4px 0;
    font-size: 18px;
}

.entity-type {
    color: var(--text-dim, #888);
    margin: 0 0 12px 0;
}

.entity-content {
    white-space: pre-wrap;
    font-family: var(--font-mono, monospace);
    font-size: 13px;
    line-height: 1.5;
    background: var(--input-bg, #0e0e1e);
    padding: 12px;
    border-radius: 4px;
    overflow-x: auto;
}

.placeholder {
    color: var(--text-faint, #666);
    font-style: italic;
    text-align: center;
    padding-top: 40px;
}

/* Inspector panel — right sidebar */
.inspector-panel {
    width: 250px;
    min-width: 180px;
    overflow-y: auto;
    border-inline-start: 1px solid var(--border, #333);
    padding: 8px;
    flex-shrink: 0;
}

/* S9 (`B-239`): a narrow Entity Tree stacks — tree, document, inspector — as
   the phone's `@media` block below does for the screen. Measured before: the
   Inspector stuck out of a 360px window by 177px. */
@container (max-width: NARROW_CONTENT) {
    .entity-browser { flex-direction: column; overflow-y: auto; }
    .entity-browser > .tree-panel {
        width: auto; min-width: 0; border-inline-end: none;
        border-bottom: 1px solid var(--border, #333); max-height: 200px;
    }
    .entity-browser > .inspector-panel {
        width: auto; min-width: 0; border-inline-start: none;
        border-top: 1px solid var(--border, #333); max-height: 200px;
    }
    /* A row holding a 44-character peer id scrolled the tree sideways by up
       to 103px at 320px (the sweep). S9: a long id ellipsizes — the selected
       row's whole path is the Inspector's. */
    .entity-browser .tree-row { overflow: hidden; text-overflow: ellipsis; }
}

.inspector-panel h2 {
    margin: 0 0 8px 0;
    font-size: 16px;
}

.inspector-panel dl {
    margin: 0;
}

.inspector-panel dt {
    font-weight: bold;
    color: var(--title-muted, #a0a0c0);
    margin-top: 6px;
}

.inspector-panel dd {
    margin: 2px 0 0 0;
}

.inspector-panel code {
    font-family: var(--font-mono, monospace);
    font-size: 12px;
    background: var(--input-bg, #0e0e1e);
    padding: 1px 4px;
    border-radius: 2px;
}

.raw-hash {
    font-family: var(--font-mono, monospace);
    font-size: 11px;
    word-break: break-all;
    background: var(--input-bg, #0e0e1e);
    padding: 8px;
    border-radius: 4px;
}

/* Scanner section */
.scan-section {
    padding: 8px 12px;
    border-bottom: 1px solid var(--border, #333);
}

.scan-preview {
    margin-top: 8px;
}

.scan-status {
    color: var(--text-dim, #888);
    font-size: 12px;
    margin: 4px 0;
}

/* Peer Management window */
.peer-mgmt {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 12px;
}

.peer-mgmt-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
}

.peer-mgmt-header h2 {
    margin: 0;
}

/* The create-peer form (shown when the S8 "Add a peer" collapsible is open;
   the shared collapsible_header renders the trigger). Hidden via inline
   display:none when collapsed — see dom/peer_management.rs. */
.peer-create-panel {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
    margin-top: 8px;
}

/* Deliberately NOT theme::INPUT (block/width:100%): inside the button
   flex row that collapses to a sliver. Keep a usable min width; the
   input wraps to its own line when the panel runs out of space. */
.peer-create-alias {
    flex: 1 1 160px;
    min-width: 140px;
    background: var(--input-bg, #0e0e1e);
    color: var(--text, #e0e0e0);
    border: 1px solid var(--border-strong, #444);
    padding: 4px 8px;
    font-family: var(--font-mono, monospace);
    font-size: 12px;
    border-radius: 3px;
    box-sizing: border-box;
}

/* The kind selector — same flex-in-row reasons as `.peer-create-alias`
   (theme::SELECT is block/width:100% and would collapse here). */
.peer-create-kind {
    flex: 0 1 auto;
    background: var(--input-bg, #0e0e1e);
    color: var(--text, #e0e0e0);
    border: 1px solid var(--border-strong, #444);
    padding: 4px 8px;
    font-size: 12px;
    border-radius: 3px;
    box-sizing: border-box;
}

/* S6 hint: the plain-language description of the selected create-peer kind.
   Full-width (flex-basis 100%) so it wraps to its own line below the
   select/alias/Add row; dim so it reads as helper text, not a control. */
.peer-create-hint {
    flex: 1 1 100%;
    margin-top: 4px;
    color: var(--text-dim, #888);
    font-size: 12px;
}

.peer-table-wrap {
    overflow-x: auto;
}

.peer-table {
    width: 100%;
    border-collapse: collapse;
}

.peer-table th {
    text-align: start;
    padding: 8px 10px;
    border-bottom: 2px solid var(--border-bold, #555);
    color: var(--text-dim, #999);
    font-size: 0.8em;
    text-transform: uppercase;
    letter-spacing: 0.05em;
}

.peer-table td {
    padding: 8px 10px;
    border-bottom: 1px solid var(--border, #333);
    vertical-align: middle;
}

.peer-table td.id {
    font-family: var(--font-mono, monospace);
    white-space: nowrap;
}

.peer-table td.actions {
    white-space: nowrap;
}

.peer-table td.addr-stopped {
    font-size: 0.85em;
    color: var(--text-faint, #886);
}

.peer-table td.addr-list,
.peer-table td.addr-none {
    font-family: var(--font-mono, monospace);
    font-size: 0.85em;
}

.peer-table td.addr-list {
    color: var(--text-muted, #aaa);
}

/* System Overview — the peer identity line inside each card. */
.sysov-peer-line {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
}
.sysov-peer-id {
    font-family: var(--font-mono, monospace);
    font-size: 0.9em;
    white-space: nowrap;
}

/* Group-label row — sets System peers apart from user-created peers. */
.peer-table tr.peer-group td {
    padding: 12px 10px 4px;
    color: var(--text-dim, #888);
    font-size: 0.72em;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    border-bottom: 1px solid var(--border, #333);
}
.peer-group-sub {
    color: var(--text-faint, #666);
    text-transform: none;
    letter-spacing: 0;
    margin-inline-start: 8px;
}

/* Per-row badge — color comes from kind modifier. */
.peer-badge {
    font-size: 0.75em;
    border: 1px solid currentColor;
    border-radius: 3px;
    padding: 1px 6px;
}

.peer-badge.primary { color: var(--peer-primary, #6b8); }
.peer-badge.local   { color: var(--peer-local, #8ab); }
.peer-badge.remote  { color: var(--peer-remote, #b8a); }
/* Role: infra (System) vs user-created (User). */
.peer-badge.system  { color: var(--peer-primary, #6b8); }
.peer-badge.user    { color: var(--peer-local, #8ab); }

/* Where-it-runs / how-it-persists chips — neutral, sit after the role badge. */
.peer-chip {
    font-size: 0.7em;
    color: var(--text-faint, #999);
    border: 1px solid var(--border, #333);
    border-radius: 3px;
    padding: 1px 5px;
    margin-inline-start: 4px;
    white-space: nowrap;
}

.peer-saved {
    font-size: 0.7em;
    color: var(--text-faint, #666);
    margin-inline-start: 4px;
}

.peer-action-delete {
    margin-inline-start: 6px;
}

/* Peer Connections — backend peer rows */
.peer-conn-backend-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 6px;
}

.peer-conn-backend-info {
    font-family: var(--font-mono, monospace);
    font-size: 0.85em;
    color: var(--text-muted, #aaa);
}

/* My Peers' map, drawn twice (`dom/system_overview.rs` `render_map`): three columns, or on a phone an
   indented tree, which a phone draws large where the columns came out at about 7 px (operator 12-21 (e)). */
.mp-map-wide { display: block; }
.mp-map-narrow { display: none; }

/* ---- Responsive: narrow screens / portrait mobile ---- */

@media (max-width: 768px) {
    .mp-map-wide { display: none; }
    .mp-map-narrow { display: block; }
    /* Peers: stack heading over a full-width, wrapping create panel
       so the alias input is never squeezed out. */
    .peer-mgmt-header {
        flex-direction: column;
        align-items: stretch;
    }

    .peer-create-panel {
        width: 100%;
    }

    .peer-create-alias {
        flex: 1 1 100%;
        min-width: 0;
    }

    .peer-create-kind {
        flex: 1 1 100%;
    }

    .peer-create-panel button {
        flex: 1 1 auto;
    }

    .window-manager {
        flex-direction: column;
    }

    /* The palette collapses behind a single `☰ Menu` toggle (see .palette-shell
       below). Closed by default it's just the toggle bar, so it no longer hogs
       the screen; when opened, only the BODY scrolls (capped), and .window-area
       (flex:1) keeps the rest. This fixes both the menu-eats-the-screen and the
       can't-scroll-on-mobile regressions from the menu redesign. */
    .command-palette {
        width: auto;
        border-inline-end: none;
        border-bottom: 1px solid var(--border, #333);
        padding: 6px 8px;
        display: block;
        overflow-y: visible;
        max-height: none;
    }

    /* Split toggle bar: ☰ Menu (≈75%) | Open Windows (≈25%). Each gates its own
       panel so the active-windows list is one tap away without opening the menu. */
    .palette-bar {
        display: flex;
        gap: 6px;
    }

    .palette-toggle,
    .palette-windows-toggle {
        display: block;
        text-align: center;
        font-size: 16px; /* >=16px avoids iOS zoom-on-focus */
        font-weight: bold;
        padding: 12px 8px;
        background: transparent;
        color: var(--accent, #90d0ff);
        border: 1px solid var(--border, #333);
        border-radius: 4px;
        cursor: pointer;
        white-space: nowrap;
    }

    .palette-toggle {
        flex: 3;
        text-align: start;
    }

    .palette-windows-toggle {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* No windows → the toggle is disabled; dim it so the no-op is obvious. */
    .palette-windows-toggle:disabled {
        opacity: 0.4;
        cursor: default;
    }

    /* Both panels collapse until their respective shell class is set. */
    .palette-body,
    .palette-windows {
        display: none;
    }

    .palette-shell.menu-open > .palette-body,
    .palette-shell.windows-open > .palette-windows {
        display: block;
        max-height: 65vh;
        overflow-y: auto;
        margin-top: 6px;
    }

    /* Per-panel header bar — separates the menu from the open-windows list when
       both are open, and labels a lone-open windows panel so it's never
       ambiguous. A top accent border makes the section break obvious. */
    .palette-panel-head {
        display: block;
        font-size: 11px;
        font-weight: 700;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        color: var(--text-dim, #888);
        padding: 7px 6px 5px;
        margin-bottom: 4px;
        border-top: 2px solid var(--accent, #90d0ff);
        border-bottom: 1px solid var(--border, #333);
    }

    /* On mobile the "Open Windows" toggle + panel head already label it — hide
       the inner details summary so it isn't shown twice. */
    .palette-windows > .palette-group > summary {
        display: none;
    }

    .command-palette h3 {
        margin: 4px 0 2px 0;
        font-size: 13px;
    }

    .palette-group > summary {
        font-size: 15px;
        padding: 10px 6px;
    }

    /* Touch targets: full-width rows, ~44px tall. */
    .spawn-btn {
        display: block;
        width: 100%;
        margin: 0 0 6px 0;
        font-size: 15px;
        padding: 11px 12px;
    }

    .active-entry {
        font-size: 14px;
        padding: 8px 6px;
    }

    .close-small {
        font-size: 15px;
        padding: 6px 12px;
    }

    .command-palette select {
        font-size: 16px; /* >=16px avoids iOS zoom-on-focus */
        padding: 10px;
    }

    .window-area {
        flex: 1;
    }

    /* Entity Browser: stack panels vertically */
    .window-content,
    .entity-browser {
        flex-direction: column;
    }

    .tree-panel {
        width: auto;
        min-width: auto;
        border-inline-end: none;
        border-bottom: 1px solid var(--border, #333);
        max-height: 200px;
        overflow-y: auto;
    }

    .inspector-panel {
        width: auto;
        min-width: auto;
        border-inline-start: none;
        border-top: 1px solid var(--border, #333);
        max-height: 200px;
        overflow-y: auto;
    }

    .document-panel {
        flex: 1;
        min-height: 150px;
    }
}

/* Landscape on mobile — tree+inspector side by side, document below */
@media (max-width: 768px) and (orientation: landscape) {
    .window-content {
        flex-direction: row;
        flex-wrap: wrap;
    }

    .tree-panel {
        width: 40%;
        max-height: 150px;
        border-bottom: 1px solid var(--border, #333);
        border-inline-end: 1px solid var(--border, #333);
    }

    .inspector-panel {
        width: 58%;
        max-height: 150px;
        border-top: none;
        border-bottom: 1px solid var(--border, #333);
    }

    .document-panel {
        width: 100%;
        flex-basis: 100%;
    }
}
"#;
