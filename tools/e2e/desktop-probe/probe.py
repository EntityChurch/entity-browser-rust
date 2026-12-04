#!/usr/bin/env python3
"""Do the windowing modes actually look like what they claim? In a real engine.

`make test` gates the DECISIONS — which mode (`crate::windowing_mode`) and what
a layout's rectangles are (`crate::tiling`) — and it cannot reach the only
question a person asks: **is the palette gone, is the taskbar along the bottom,
and are those fractions real boxes on the screen?** That is geometry inside a
shadow root. The first version of this feature passed every native test while
putting the taskbar down the right-hand edge and leaving the palette a
permanent sidebar; six defects shipped that way in one session, with the native
suite green for all six. This probe is why that cannot happen again quietly.

    make desktop-probe                       # the whole thing, in the image
    python3 tools/e2e/desktop-probe/probe.py --webdriver http://localhost:4466 \
        --url http://<host>:<port>/

Needs a Selenium node (`make e2e-grid`) and a served `dist/` — `make
desktop-probe` does both. The phases: the stack baseline · the switch through
the real Settings control · desktop geometry · the start-menu popup ·
minimize/restore · an app mounting and surviving a minimize · **tiled**
geometry for all four arrangements plus the taskbar's cycler · and switching
back without residue. It prints its own count; do not quote one from here.

⚠ **What it does NOT establish.** The app it mounts is the baked `calculator`,
which has nothing ticking — so `display: none` preserving the *element* is
measured (it is the same `<iframe>` before and after), but whether the
*document inside* kept RUNNING across a minimize is not. A hidden element's
timers and `rAF` are throttled, so a minimized VM probably pauses. See
`docs/plans/DESIGN-2026-10-25-a-WINDOWING-MODES-…` §5.

⚠ **Firefox only unless you ask otherwise** (`DESKTOP_BROWSER=chrome`). Nothing
here has been run in two engines.
"""
import argparse
import json
import sys
import urllib.request

TIMEOUT = 30


def wd(method, url, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
        return json.loads(r.read() or b"{}")


def new_session(base, browser="firefox"):
    caps = {"capabilities": {"alwaysMatch": {
        "browserName": browser,
        "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "900"]},
        "goog:chromeOptions": {"args": ["--headless=new", "--window-size=1400,900"]},
    }}}
    return wd("POST", f"{base}/session", caps)["value"]["sessionId"]


def script(base, sid, src, args=None):
    return wd("POST", f"{base}/session/{sid}/execute/sync",
              {"script": src, "args": args or []})["value"]


# Everything lives in a shadow root on #dom-layer, so every probe reaches
# through it. `offsetParent`/`getBoundingClientRect` are the only honest
# answers to "is it on screen and where".
PROBE = r"""
const host = document.getElementById('dom-layer');
if (!host || !host.shadowRoot) return {err: 'no shadow root'};
const sr = host.shadowRoot;
const q = (s) => sr.querySelector(s);
const box = (el) => {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  const cs = getComputedStyle(el);
  return {x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width),
          h: Math.round(r.height), display: cs.display,
          visible: cs.display !== 'none' && r.width > 0 && r.height > 0};
};
const root = q('.window-manager');
// ⭐⭐ The PILL a drag handle draws — its own box, not the element's.
// The operator read the two handles' styling off the screen and was right:
// two styles for one kind of bar, and a whole-bar highlight is worse than a
// small highlight in the middle. The window grip had a centred pill; the
// boundary handle filled its whole 10px box with the accent. One visual language now, held by one
// CSS rule — and this is how a browser can say so, because a `::after` is
// invisible to every selector-level check.
const pill = (el) => {
  if (!el) return null;
  const cs = getComputedStyle(el, '::after');
  return {w: cs.width, h: cs.height, bg: cs.backgroundColor,
          radius: cs.borderRadius, content: cs.content};
};
// …and whether the element itself paints. A handle whose own box has a
// background is the full-bleed bar coming back.
const ownBg = (el) => el ? getComputedStyle(el).backgroundColor : null;
return {
  viewport: {w: window.innerWidth, h: window.innerHeight},
  // ⭐ TWO axes since 2026-10-26 (DESIGN-2026-10-26-b §5.2): `data-layout` is
  // what the window area does with its children, `data-bar` is where the
  // furniture is. The single `data-mode` they replaced is GONE, and a native
  // gate fails if it reappears in the stylesheet.
  layout: root ? root.getAttribute('data-layout') : null,
  bar: root ? root.getAttribute('data-bar') : null,
  menuOpen: root ? root.hasAttribute('data-menu-open') : null,
  flexDirection: root ? getComputedStyle(root).flexDirection : null,
  host: box(host),
  hostLayout: host.getAttribute('data-layout'),
  hostBar: host.getAttribute('data-bar'),
  // ⚠ **BY AXIS, and `grip` is still the HEIGHT one.** Both grips are built
  // into every section (a mode switch may not restructure the tree a running
  // app lives in), so a bare `.win-grip` now matches two elements and
  // `querySelector` would silently answer about whichever is first in DOM
  // order — which is the height grip, i.e. the old claim would have stayed
  // green in the row while the control under test was the other one.
  grip: box(q('.win-grip[data-axis="y"]')),
  // ⚠ With the OWNER's instance id: "the window whose grip I dragged got
  // wider" is the claim, and reading it off a sorted position would make the
  // check depend on DOM order matching screen order.
  gripW: (() => { const el = q('.win-grip[data-axis="x"]'); if (!el) return null;
      const w = el.closest('.window');
      return Object.assign(box(el), {owner: w ? w.getAttribute('data-instance') : null}); })(),
  // Every grip on the surface, so "exactly one is reachable in this layout" is
  // a claim that can be made at all.
  grips: [...sr.querySelectorAll('.win-grip')].map(el => {
    const b = box(el);
    return {axis: el.getAttribute('data-axis'), visible: b.visible,
            w: b.w, h: b.h, orient: el.getAttribute('aria-orientation'),
            label: el.getAttribute('aria-label'), focusable: el.getAttribute('tabindex'),
            pill: pill(el)};
  }),
  // Empty slots — places that exist with nothing in them. The thing i3's model
  // cannot hold (§1.2), so "it has a real box on screen" is the claim.
  slots: [...sr.querySelectorAll('.slot-empty')].map(el => {
    const b = box(el);
    return {slot: el.getAttribute('data-slot'),
            focus: el.hasAttribute('data-slot-focus'),
            visible: b.visible, x: b.x, y: b.y, w: b.w, h: b.h,
            hasOpen: !!el.querySelector('[data-field="slot-open"]'),
            hasRemove: !!el.querySelector('[data-field="slot-remove"]'),
            // WHERE the remove button is, not just that it exists. The
            // operator's correction: it belongs in the corner every other box
            // on this surface is dismissed from, not stacked under the primary
            // action in the middle.
            removeBox: (() => { const b = el.querySelector('[data-field="slot-remove"]');
                                return b ? box(b) : null; })(),
            arrows: el.querySelectorAll('.split-arrow').length};
  }),
  // ⭐ The resize handles (`crate::parcel::Boundary`), one per line between two
  // tiles. `DESIGN-2026-10-26-b` §5.4.
  dividers: [...sr.querySelectorAll('.slot-divider')].map(el => {
    const b = box(el);
    const r = el.getBoundingClientRect();
    const cx = r.x + r.width / 2, cy = r.y + r.height / 2;
    // ⚠⚠ **HIT-TESTING, not existence** — the REVEAL_ARROWS lesson one layer
    // out. There the control was `display: none` and clicked fine; here it
    // would be painted, visible, and under a tile.
    //
    // ⚠ And it is sampled at THREE points, across the handle, not just at its
    // centre — found by falsifying: the centre of a handle is in the 4 px gap
    // between two tiles, where no tile is painted at all, so a centre-only
    // hit-test passes even with `z-index: 99` on every tile. The handle is
    // 10 px wide *precisely so that it overlaps 3 px into each neighbour*, and
    // those overlapping pixels are the ones a stacking mistake takes away.
    // Two steps per point because the content is in a shadow root: the
    // document's answer is the HOST, and the host's root has to be asked again.
    // ⚠⚠ **Across the handle's THICKNESS, which is its width on one axis and
    // its height on the other.** This sampled `r.width` for both, so on a
    // horizontal handle (1400×10) it probed 1, 700 and 1399 px DOWN from the
    // top edge — two points nowhere near the 10 px bar — and reported
    // `hits: [true, false, false]` as if the product had a stacking bug. It
    // only ever ran against vertical handles until the desks increment left the
    // suite on a rows arrangement. A gate whose coordinates assume one
    // orientation is a gate that invents a defect in the other.
    const thick = (el.getAttribute('data-axis') === 'x') ? r.width : r.height;
    const hits = (b.visible ? [1, thick / 2, thick - 1] : []).map(off => {
      const px = (el.getAttribute('data-axis') === 'x') ? r.x + off : cx;
      const py = (el.getAttribute('data-axis') === 'x') ? cy : r.y + off;
      const outer = document.elementFromPoint(px, py);
      const inner = (outer && outer.shadowRoot)
        ? outer.shadowRoot.elementFromPoint(px, py) : outer;
      return !!(inner && (inner === el || el.contains(inner)));
    });
    return {key: el.getAttribute('data-boundary'), axis: el.getAttribute('data-axis'),
            role: el.getAttribute('role'), orient: el.getAttribute('aria-orientation'),
            label: el.getAttribute('aria-label'), focusable: el.getAttribute('tabindex'),
            valuenow: el.getAttribute('aria-valuenow'),
            visible: b.visible, x: b.x, y: b.y, w: b.w, h: b.h,
            cx: Math.round(cx), cy: Math.round(cy), tag: el.__probeTag || null,
            pill: pill(el), ownBg: ownBg(el),
            hits: hits, onTop: hits.length === 3 && hits.every(Boolean)};
  }),
  // ⚠ Counted across the WHOLE surface, not per slot, and deliberately: *"no
  // slot card is drawn"* and *"no slot card has a remove button"* are different
  // claims, and the second one asked per-slot is vacuously true whenever the
  // first holds — a check that cannot fail. This one can.
  removeBtns: sr.querySelectorAll('[data-field="slot-remove"]').length,
  dragShield: (() => { const a = q('.window-area'); return a
      ? {on: a.classList.contains('divider-drag'),
         axis: a.getAttribute('data-drag-axis')} : null; })(),
  surfaceBtn: (() => { const b = q('.window header .winctl'); return b
      ? {glyph: b.textContent, title: b.getAttribute('title'), box: box(b)} : null; })(),
  // A window's close `×` and the box it sits in — the reference an empty
  // slot's `×` is compared against. *"You made the remove slot a different
  // format than the X; it's a smaller X, not the same inset."*
  closeBtn: (() => { const b = q('.window header .close'); if (!b) return null;
      const w = b.closest('.window');
      return {box: box(b), owner: w ? box(w) : null}; })(),
  // ⭐ Does any window's control cluster stay INSIDE its own tile? The rect is
  // reported here; the hit test (HIT) is what proves nothing paints over the
  // neighbour, because a clipped element still reports its full box.
  ctls: [...sr.querySelectorAll('.window')].map(w => {
    const c = w.querySelector('.winctls');
    const b = box(w);
    return {id: w.getAttribute('data-instance'), win: b,
            box: c ? box(c) : null,
            inside: !!(c && b.visible && box(c).x + box(c).w <= b.x + b.w + 1)};
  }),
  palette: box(q('.command-palette')),
  // The blank-surface hint, and WHICH of its two things it is saying (B-36).
  emptyState: (() => { const el = q('.window-empty-state'); return el
      ? {variant: el.getAttribute('data-variant'),
         text: (el.textContent || '').slice(0, 120), box: box(el)} : null; })(),
  area: box(q('.window-area')),
  taskbar: box(q('.taskbar')),
  start: box(q('.tb-start')),
  paletteWindows: box(q('.palette-windows')),
  tbWins: [...sr.querySelectorAll('.tb-win')].map(b => ({
    title: b.textContent, current: b.hasAttribute('data-current'),
    parked: b.hasAttribute('data-parked'),
    // Which desk an off-screen window is on, if it is on one at all. `null`
    // means genuinely parked — the bench — which is a different sentence.
    desk: b.getAttribute('data-desk'),
    id: b.getAttribute('data-instance')})),
  // ⚠ `authored` is READ ON PURPOSE even though nothing writes it any more:
  // it was the visible half of the clean↔authored bit (B-40), and a check that
  // the attribute is GONE is how a re-introduction of that mode gets caught.
  tbTile: (() => { const b = q('.tb-tile'); return b
      ? {label: b.textContent, preset: b.getAttribute('data-preset'),
         authored: b.hasAttribute('data-authored'), box: box(b)} : null; })(),
  // ⭐ The desk strip (`crate::desks`) — `1 2 3 +`, in the desks mode only.
  desks: [...sr.querySelectorAll('.tb-desk:not(.tb-desk-add)')].map(b => ({
    n: b.textContent, id: b.getAttribute('data-desk-id'),
    current: b.hasAttribute('data-current'),
    vacant: b.hasAttribute('data-vacant'), box: box(b)})),
  deskAdd: (() => { const b = q('.tb-desk-add'); return b ? box(b) : null; })(),
  overflow: root ? root.getAttribute('data-overflow') : null,
  // ⭐ Where a new window appears (`crate::window_order`). On the window AREA
  // only — it is a preference, not an axis of the mode, and the two scrolling
  // layouts take their order from its flex direction.
  newOrder: (() => { const a = q('.window-area');
      return a ? a.getAttribute('data-neworder') : null; })(),
  areaFlex: (() => { const a = q('.window-area');
      return a ? getComputedStyle(a).flexDirection : null; })(),
  // ⭐⭐ The palette's *Open Windows* group, IN THE ORDER IT IS DRAWN. The
  // other half of the operator's *"the open windows stack … and the location
  // and the view is actually not matching"*: the claim is that this list and
  // the column on screen are one sequence, and that cannot be asked without
  // reading both.
  openList: [...sr.querySelectorAll('.active-entry')].map(e => ({
      id: e.getAttribute('data-instance'),
      title: ((e.querySelector('.active-title') || {}).textContent || '').trim()})),
  // ⚠ DOM order, which is NEWEST FIRST — sections are prepended. Every
  // ordering claim below sorts by `id` instead; see the probe header.
  sections: [...sr.querySelectorAll('.window')].map(s => {
    const b = box(s);
    const t = s.querySelector('header h3');
    return {id: s.getAttribute('data-instance'), cls: s.className,
            title: t ? (t.textContent || '').trim() : null,
            visible: b.visible, x: b.x, y: b.y, w: b.w, h: b.h,
            size: s.getAttribute('data-size'),
            slot: s.getAttribute('data-slot'),
            slotFocus: s.hasAttribute('data-slot-focus'),
            // The inline geometry the tiled reconcile writes — and must remove
            // again when the arrangement is left.
            inline: {position: s.style.position, left: s.style.left,
                     top: s.style.top, width: s.style.width, height: s.style.height}};
  }),
};
"""

# Mount a demo app (the `demo-apps` feature bakes `calculator`) and TAG its
# iframe element, so a later check can tell "the same element survived" from
# "a new one was created". Element identity is the honest question here: a
# reparent or a rebuild would replace it, and that is what restarts an app.
LAUNCH_AND_TAG = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const want = arguments[0].toLowerCase();
const cards = [...sr.querySelectorAll('button, [role=button], .gm-card, a')];
const c = cards.find(x => (x.textContent||'').toLowerCase().includes(want));
if (!c) return 'no launcher entry for ' + want;
c.click();
return 'launched ' + (c.textContent||'').trim().slice(0, 40);
"""

TAG_FRAME = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const f = sr.querySelector('iframe');
if (!f) return {found: false};
if (f.__probeTag === undefined) f.__probeTag = 'tagged-' + Date.now();
const r = f.getBoundingClientRect();
return {found: true, tag: f.__probeTag, w: Math.round(r.width), h: Math.round(r.height),
        sandbox: f.getAttribute('sandbox') ? 'yes' : 'no'};
"""

CLICK = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const el = sr.querySelector(arguments[0]);
if (!el) return 'missing: ' + arguments[0];
el.click();
return 'clicked';
"""

# ⚠ The picker is RADIO ROWS, not a `<select>` — changed 2026-10-27 so that each
# mode can carry its own one-line description (an `<option>` cannot). A click,
# not a dispatched `change`: that is what a person does and what the row's
# listener is bound to.
SET_MODE = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const r = [...sr.querySelectorAll('input[type=radio]')].find(x =>
  (x.getAttribute('name') || '').startsWith('windowing-mode')
  && x.getAttribute('value') === arguments[0]);
if (!r) return 'no mode radio found for ' + arguments[0];
r.click();
return 'set ' + r.getAttribute('value');
"""

# ⭐ Where a new window appears (`crate::window_order`). A `<select>`, so a
# dispatched `change` is what the listener is bound to — unlike the mode
# picker's radio rows above, which take a click.
SET_NEW_ORDER = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const s = [...sr.querySelectorAll('select')].find(x =>
  (x.getAttribute('name') || '').startsWith('new-window-at'));
if (!s) return 'no new-window-at select found';
s.value = arguments[0];
s.dispatchEvent(new Event('change', {bubbles: true}));
return 'set ' + s.value;
"""

# What the picker looks like: one row per mode, each with its own description,
# and NO constant explainer block under the group.
MODE_PICKER = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const rows = [...sr.querySelectorAll('input[type=radio]')].filter(x =>
  (x.getAttribute('name') || '').startsWith('windowing-mode'));
// ⚠⚠ **PER GROUP.** The group name carries the window id on purpose, so two
// open Settings windows do not share checked state — and this suite opens
// Settings twice, so `count` is 10 and `checked` is two values whenever both
// have rendered. Reading *"exactly one radio in the document is checked"* made
// the gate depend on a race it never declared: it passed only while the second
// window had not painted yet, and a timing change anywhere turned a correct
// surface into a failure. The invariant is one checked row per group.
const groups = {};
for (const r of rows) {
  const g = r.getAttribute('name');
  (groups[g] = groups[g] || []).push(r);
}
return {
  count: rows.length,
  groups: Object.keys(groups).length,
  checkedPerGroup: Object.values(groups).map(g => g.filter(r => r.checked).length),
  values: rows.map(r => r.getAttribute('value')),
  checked: rows.filter(r => r.checked).map(r => r.getAttribute('value')),
  // The description belongs to the row above it: the <label> is the radio's
  // parent, and the hint is that label's next sibling.
  described: rows.map(r => {
    const after = r.parentElement && r.parentElement.nextElementSibling;
    const txt = after && after.tagName === 'P' ? (after.textContent || '') : '';
    return {value: r.getAttribute('value'), len: txt.trim().length};
  }),
  // The retired block. `<details>` in the Windows card at all is the failure.
  explainers: [...sr.querySelectorAll('details')].filter(d =>
    /slot|Platz|emplacement/i.test(d.textContent || '')).length,
};
"""

# ⭐⭐ WHAT IS PAINTED AT A POINT, and which window owns it. The honest answer to
# *"the window bar overflows into the window to its right"*, and the only one:
# `getBoundingClientRect` reports a clipped element's FULL box, so a rect-based
# check cannot tell "contained by `overflow: hidden`" from "spilling over the
# neighbour". A hit test can.
HIT = r"""
const host = document.getElementById('dom-layer');
const sr = host.shadowRoot;
const outer = document.elementFromPoint(arguments[0], arguments[1]);
const el = (outer && outer.shadowRoot) ? outer.shadowRoot.elementFromPoint(
  arguments[0], arguments[1]) : outer;
if (!el) return {hit: null};
const own = el.closest ? el.closest('.window, .slot-empty') : null;
return {hit: el.className || el.tagName,
        owner: own ? (own.getAttribute('data-instance')
                      || 'slot' + own.getAttribute('data-slot')) : null};
"""

# Spawn a window by clicking its palette button. Buttons carry the type name in
# a data attribute or their text; match on text to stay independent of the
# palette's internals.
SPAWN = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const want = arguments[0].toLowerCase();
const btns = [...sr.querySelectorAll('.command-palette button')];
const b = btns.find(x => (x.textContent||'').toLowerCase().includes(want));
if (!b) return 'no button for ' + want + ' (saw ' + btns.length + ')';
b.click();
return 'spawned ' + b.textContent.trim();
"""


# ⚠⚠ The split arrows are revealed by CSS (`:hover` / `:focus-within`), and
# `el.click()` fires on a `display: none` element perfectly happily. So a probe
# that just clicked one would go green while NOBODY COULD REACH THE FEATURE —
# the exact shape of the six defects this file exists to prevent. This focuses
# the `⊞` toggle the way a keyboard or a tap does, then REPORTS whether the
# arrows actually became visible. The caller asserts on that before clicking.
REVEAL_ARROWS = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const host = sr.querySelector(arguments[0]);
if (!host) return {err: 'no strip host: ' + arguments[0]};
const toggle = host.querySelector('.split-toggle');
const arrows = host.querySelector('.split-arrows');
if (!toggle || !arrows) return {err: 'strip has no toggle/arrows'};
const before = getComputedStyle(arrows).display;
toggle.focus();
toggle.click();
const after = getComputedStyle(arrows).display;
const r = arrows.getBoundingClientRect();
return {before: before, after: after,
        reachable: after !== 'none' && r.width > 0 && r.height > 0,
        w: Math.round(r.width), h: Math.round(r.height),
        count: arrows.querySelectorAll('.split-arrow').length};
"""


# The strip's geometry, as it stands RIGHT NOW — read while the pointer is
# hovering it, so the arrows' real boxes are available to aim at.
#
# ⚠ `blur` first, on request: the `⊞` press latches the panel open through
# `:focus-within` (deliberately), and a latched panel would make the HOVER
# journey below pass whatever the gap is. The two fixes have to be gated
# separately or each one hides the other's regression.
STRIP_GEOM = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
if (arguments[1] && sr.activeElement && sr.activeElement.blur) sr.activeElement.blur();
const host = sr.querySelector(arguments[0]);
if (!host) return {err: 'no strip host: ' + arguments[0]};
const bx = (el) => { const r = el.getBoundingClientRect(); const cs = getComputedStyle(el);
  return {x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width),
          h: Math.round(r.height), display: cs.display,
          cx: Math.round(r.x + r.width / 2), cy: Math.round(r.y + r.height / 2),
          visible: cs.display !== 'none' && r.width > 0 && r.height > 0}; };
const toggle = host.querySelector('.split-toggle');
const panel = host.querySelector('.split-arrows');
return {
  focused: sr.activeElement ? (sr.activeElement.className || sr.activeElement.tagName) : null,
  toggle: toggle ? bx(toggle) : null,
  panel: panel ? bx(panel) : null,
  arrows: [...host.querySelectorAll('.split-arrow')].map(a =>
    Object.assign(bx(a), {dir: a.getAttribute('data-dir')})),
  // ⭐ The GAP between the toggle's box and the panel's: the number that made
  // this control unreachable. Signed, in CSS px, along the inline axis.
  gap: (toggle && panel && panel.getBoundingClientRect().width > 0)
    ? Math.round(toggle.getBoundingClientRect().left
                 - panel.getBoundingClientRect().right)
    : null,
};
"""

# Tag every handle, so a later read can tell "the same element survived the
# drag" from "a new one was built under the pointer". That distinction is the
# whole reason `sync_dividers` reconciles instead of rebuilding — a rebuilt
# handle ends the drag holding it, with the button still down.
TAG_DIVIDERS = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
window.__pdSeq = window.__pdSeq || 0;
return [...sr.querySelectorAll('.slot-divider')].map(el => {
  if (el.__probeTag === undefined) el.__probeTag = 'd' + (++window.__pdSeq);
  return {key: el.getAttribute('data-boundary'), tag: el.__probeTag};
});
"""

# Focus an element the way a keyboard does, then send one key to it. Returns
# whether the focus actually landed — a `tabindex` that is missing makes the
# `focus()` a silent no-op and the key then goes to the document.
PRESS_KEY = r"""
const sr = document.getElementById('dom-layer').shadowRoot;
const el = sr.querySelector(arguments[0]);
if (!el) return {err: 'missing: ' + arguments[0]};
el.focus();
const landed = sr.activeElement === el;
el.dispatchEvent(new KeyboardEvent('keydown',
  {key: arguments[1], bubbles: true, cancelable: true}));
return {focused: landed, key: arguments[1]};
"""


def actions_drag(base, sid, x0, y0, x1, y1, steps=5):
    """A **real** pointer drag through the WebDriver Actions API.

    ⚠ Not synthetic `dispatchEvent`s, and the difference is the point: this
    pointer is hit-tested by the browser, so it only reaches the handle if the
    handle is actually on top, and `setPointerCapture` gets a live pointer id
    the way it does for a person. A dispatched `pointermove` would arrive at
    the listener whatever was painted over it — which is the same false green
    `el.click()` on a `display: none` button gives.

    Viewport origin, because the handles live in a shadow root and their
    coordinates come back from `getBoundingClientRect` in exactly these units.
    """
    acts = [
        {"type": "pointerMove", "duration": 0, "origin": "viewport",
         "x": int(x0), "y": int(y0)},
        {"type": "pointerDown", "button": 0},
    ]
    for i in range(1, steps + 1):
        acts.append({"type": "pointerMove", "duration": 40, "origin": "viewport",
                     "x": int(x0 + (x1 - x0) * i / steps),
                     "y": int(y0 + (y1 - y0) * i / steps)})
    acts.append({"type": "pointerUp", "button": 0})
    wd("POST", f"{base}/session/{sid}/actions",
       {"actions": [{"type": "pointer", "id": "probe-mouse",
                     "parameters": {"pointerType": "mouse"}, "actions": acts}]})
    # Release the input state, or the next drag inherits a pressed button.
    try:
        wd("DELETE", f"{base}/session/{sid}/actions")
    except Exception:
        pass


def actions_hover(base, sid, points, step_px=1, cap=400):
    """Walk a **real** pointer through `points` with no button down.

    ⚠⚠ **The one gesture a `click()` probe can never stand in for.** A control
    revealed by `:hover` is reached by *travelling* to it, and the travel is
    where it can be lost: the pointer leaves the element that is doing the
    revealing, and anything between the two that is neither of them un-hovers
    the lot. That is exactly how 2px of `calc(100% + 2px)` made the split
    arrows unreachable with a mouse while every existence check stayed green.

    ⚠⚠ **ONE CSS PIXEL PER STEP, and that number was earned by a falsification
    that came back green.** This interpolated each leg in six steps, which over
    a 27px journey is 4.5px a step — so with the 2px gap deliberately put back,
    the walk *stepped over it*: no event ever landed in the dead zone, the
    hover was never lost, and the check passed against the very defect it was
    written for. A gate whose resolution is coarser than the bug it hunts is a
    gate that reports clean. `cap` is a bound on the actions list for a long
    journey, not a resolution anybody should rely on.
    """
    acts = []
    prev = None
    for (x, y) in points:
        if prev is None:
            acts.append({"type": "pointerMove", "duration": 0, "origin": "viewport",
                         "x": int(x), "y": int(y)})
        else:
            span = max(abs(x - prev[0]), abs(y - prev[1]))
            steps = max(1, min(cap, int(span / max(step_px, 1))))
            for i in range(1, steps + 1):
                acts.append({"type": "pointerMove", "duration": 8, "origin": "viewport",
                             "x": int(prev[0] + (x - prev[0]) * i / steps),
                             "y": int(prev[1] + (y - prev[1]) * i / steps)})
        prev = (x, y)
    wd("POST", f"{base}/session/{sid}/actions",
       {"actions": [{"type": "pointer", "id": "probe-mouse",
                     "parameters": {"pointerType": "mouse"}, "actions": acts}]})


def actions_click(base, sid, x, y):
    """A **real** press and release at a point — not `el.click()`.

    The difference that matters here is *focus*: `el.click()` dispatches the
    activation behaviour and nothing else, so a probe that wants to know
    whether pressing a control leaves it focused has to press it the way a
    hand does and let the engine decide.
    """
    wd("POST", f"{base}/session/{sid}/actions",
       {"actions": [{"type": "pointer", "id": "probe-mouse",
                     "parameters": {"pointerType": "mouse"},
                     "actions": [
                         {"type": "pointerMove", "duration": 0, "origin": "viewport",
                          "x": int(x), "y": int(y)},
                         {"type": "pointerDown", "button": 0},
                         {"type": "pointerUp", "button": 0},
                     ]}]})
    try:
        wd("DELETE", f"{base}/session/{sid}/actions")
    except Exception:
        pass


def settle(base, sid, src, pred, tries=12):
    """Poll until `pred` holds, then return the state — **and return it anyway
    if it never does.**

    ⚠ The difference from [`wait_for`] is the failure mode, and it matters: a
    timeout there is `SystemExit`, which aborts the run and skips every check
    after it. Use this where the thing being waited for is itself the subject
    of a `ck`, so a regression is reported *by name* with the values that were
    actually read, instead of killing the suite.
    """
    import time
    v = None
    for _ in range(tries):
        v = script(base, sid, src)
        if isinstance(v, dict) and not v.get("err") and pred(v):
            return v
        time.sleep(0.25)
    return v


def wait_for(base, sid, src, pred, what, tries=40):
    import time
    for _ in range(tries):
        v = script(base, sid, src)
        if isinstance(v, dict) and v.get("err"):
            time.sleep(0.5)
            continue
        if pred(v):
            return v
        time.sleep(0.5)
    raise SystemExit(f"FAIL: timed out waiting for {what}; last = {json.dumps(v)[:600]}")


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--webdriver", default="http://localhost:4466")
    ap.add_argument("--url", required=True)
    ap.add_argument("--browser", default="firefox")
    a = ap.parse_args(argv[1:])
    base = a.webdriver.rstrip("/")

    sid = new_session(base, a.browser)
    fails, checks = [], []

    def ck(name, ok, detail=""):
        checks.append((name, ok, detail))
        if not ok:
            fails.append(name)
        print(f"  {'PASS' if ok else 'FAIL'}  {name}" + (f"  — {detail}" if detail else ""))

    try:
        wd("POST", f"{base}/session/{sid}/url", {"url": a.url})
        print(">>> booting the app")
        st = wait_for(base, sid, PROBE, lambda v: v.get("palette"), "the shell to render")
        print(f"    viewport {st['viewport']}  layout={st['layout']}/{st['bar']}  flex={st['flexDirection']}")

        # --- stack mode (the baseline) must be unchanged -------------------
        print("\n=== stack mode (baseline)")
        ck("stack: palette is a visible sidebar", st["palette"]["visible"]
           and st["palette"]["x"] < 50 and st["palette"]["h"] > 200,
           json.dumps(st["palette"]))
        ck("stack: shell lays out as a row", st["flexDirection"] == "row", st["flexDirection"])
        ck("stack: taskbar is hidden", not st["taskbar"]["visible"],
           st["taskbar"]["display"])
        ck("stack: the pane keeps its 4px card inset", st["host"]["x"] == 4,
           f"host.x={st['host']['x']}")

        # --- ⭐ the scrolling ROW: the column's twin on the other axis -------
        # `Layout::Row`, asked for beside the column: *"we may as well do a
        # scrolling rows."* Two windows are enough to prove the axis flipped —
        # same y, ascending x, each one the full height of the surface — and the
        # sidebar has to stay, because this layout has no taskbar.
        print("\n=== the scrolling row (switching via the real Settings control)")
        print("   ", script(base, sid, SPAWN, ["settings"]))
        st = wait_for(base, sid, PROBE, lambda v: v.get("sections"), "a window to open")
        # ⚠ System Monitor, and the choice is not arbitrary: later phases spawn
        # Apps, Event Log and Storage and count what they get back, so a window
        # opened here that one of them also opens would make its count read as a
        # product defect (and does, if singleton windows are ever on by default).
        print("   ", script(base, sid, SPAWN, ["system monitor"]))
        wait_for(base, sid, PROBE, lambda v: len(v.get("sections", [])) >= 2,
                 "a second window for the row")
        # ⚠⚠ **Give one window a REMEMBERED HEIGHT first, and the reason is a
        # falsification that came back green.** Deleting `height: auto
        # !important` from the row layout changed nothing on this phase: a fresh
        # window has no stored height, so nothing is written inline and the flex
        # row stretches it to full height by default — the rule was unfalsifiable
        # and the check could not fail. A grip drag is what makes it reachable,
        # and it is a state a person reaches by resizing a window in the column
        # and then switching layout.
        st_g = script(base, sid, PROBE)
        g = st_g.get("grip")
        # ⭐ Kept for the boundary handle, 700 lines down: *is the column's grip
        # and the slot layout's handle the same control to look at?* The two
        # live in different layouts, so the only way to compare them in one
        # engine is to carry the first one's pill across the phases.
        column_pill = next((x["pill"] for x in st_g.get("grips", [])
                            if x["axis"] == "y" and x["visible"]), None)
        print("   column grip pill:", json.dumps(column_pill))
        if g and g["visible"]:
            actions_drag(base, sid, g["x"] + g["w"] // 2, g["y"] + g["h"] // 2,
                         g["x"] + g["w"] // 2, g["y"] - 260)
            st_sz = settle(base, sid, PROBE,
                           lambda v: any(s["size"] != "natural" for s in v.get("sections", [])))
            ck("a grip drag in the column gives one window a remembered height",
               any(s["size"] != "natural" for s in st_sz["sections"]),
               json.dumps([(s["id"], s["size"], s["inline"]["height"])
                           for s in st_sz["sections"]]))

        print("   ", script(base, sid, SET_MODE, ["rows"]))
        st_r = wait_for(base, sid, PROBE, lambda v: v.get("layout") == "row",
                        "the root to carry data-layout=row")
        row = sorted([s for s in st_r["sections"] if s["visible"]], key=lambda s: s["x"])
        ck("row: both axes are written and the bar is still the sidebar",
           st_r["bar"] == "side" and st_r["hostLayout"] == "row"
           and st_r["palette"]["visible"],
           f"{st_r['layout']}/{st_r['bar']} palette={st_r['palette']['display']}")
        ck("row: the taskbar stays hidden — scrolling is how you reach a window here",
           not st_r["taskbar"]["visible"], st_r["taskbar"]["display"])
        ck("⭐⭐ row: the windows are SIDE BY SIDE — same top, ascending x",
           len(row) >= 2 and all(abs(a["y"] - b["y"]) <= 1 for a, b in zip(row, row[1:]))
           and all(a["x"] < b["x"] for a, b in zip(row, row[1:])),
           json.dumps([(s["id"], s["x"], s["y"]) for s in row]))
        # ⭐⭐ Full height INCLUDING the one carrying a remembered column height:
        # that height is a fact about a window in a scrolling column, and in a
        # row the surface sets the height. A window left at 400px in a 670px row
        # is the same class of defect as a tile's inline geometry surviving a
        # mode switch — geometry from a layout nobody is in.
        ck("⭐ row: every window is the full height of the surface, remembered height or not",
           all(abs(s["h"] - st_r["area"]["h"]) <= 10 for s in row),
           json.dumps([(s["id"], s["h"], s["size"]) for s in row])
           + f" area.h={st_r['area']['h']}")
        ck("⭐ row: a window keeps a readable width instead of being divided down",
           all(250 <= s["w"] <= 900 for s in row),
           json.dumps([(s["id"], s["w"]) for s in row]))
        # ⭐⭐ **ONE GRIP PER LAYOUT, AND IT IS THE RIGHT ONE.** The row shipped
        # with no adjustable dimension at all — *"on the scrolling rows we don't
        # have the horizontal adjustable bars; in columns we have the vertical
        # adjustable bars"* — and the column's height grip would have been a
        # control with nothing to resize, since the surface sets the height
        # here. So: the height grip is gone and the WIDTH grip is on screen.
        ck("⭐ row: the column's height grip is gone (the surface sets the height)",
           st_r["grip"] is None or not st_r["grip"]["visible"], json.dumps(st_r["grip"]))
        ck("⭐⭐ row: a WIDTH grip is on screen, down the window's trailing edge",
           st_r["gripW"] is not None and st_r["gripW"]["visible"]
           and st_r["gripW"]["h"] > st_r["gripW"]["w"],
           json.dumps(st_r["gripW"]))
        ck("row: exactly one grip is reachable, and it is the x axis",
           [g["axis"] for g in st_r["grips"] if g["visible"]][:1] == ["x"]
           and len({g["axis"] for g in st_r["grips"] if g["visible"]}) == 1,
           json.dumps(st_r["grips"]))
        # ⚠ A `role="separator"` has to say which way it moves, and it has to be
        # focusable or it is a mouse-only control — the lesson the split arrows
        # and the boundary handles were both earned on, applied to the new one
        # before it shipped rather than after.
        ck("row: the width grip is a focusable, labelled, vertical separator",
           any(g["axis"] == "x" and g["visible"] and g["orient"] == "vertical"
               and g["focusable"] == "0" and (g["label"] or "").strip()
               for g in st_r["grips"]),
           json.dumps(st_r["grips"]))
        # ⭐⭐ And it WORKS: a drag writes a width, the window takes it, and the
        # window beside it does not move. (A width that is written and has no
        # effect is the specific failure `flex: 0 0 <width>` would have caused —
        # a shorthand basis an inline `width` cannot override.)
        gw = st_r["gripW"]
        if gw and gw["visible"] and gw["owner"] and len(st_r["sections"]) >= 2:
            before = {s["id"]: s["w"] for s in st_r["sections"]}
            actions_drag(base, sid, gw["x"] + gw["w"] // 2, gw["y"] + gw["h"] // 2,
                         gw["x"] + gw["w"] // 2 + 140, gw["y"] + gw["h"] // 2)
            st_w = settle(base, sid, PROBE, lambda v: any(
                (s["size"] or "").startswith("w") for s in v.get("sections", [])))
            after = {s["id"]: s["w"] for s in st_w["sections"]}
            mine = gw["owner"]
            ck("⭐⭐ row: dragging the width grip widens that window by what was dragged",
               after.get(mine, 0) - before.get(mine, 0) >= 100,
               json.dumps({"owner": mine, "before": before, "after": after,
                           "size": [(s["id"], s["size"]) for s in st_w["sections"]]}))
            ck("row: and every other window keeps its own width",
               all(abs(after.get(i, -1) - w) <= 2 for i, w in before.items() if i != mine),
               json.dumps({"before": before, "after": after}))
            # ⚠ `data-size` carries the axis, because a bare number on two axes
            # is two facts spelled the same way.
            ck("row: the applied width is reported on its own axis (`w…`)",
               any(s["id"] == mine and (s["size"] or "").startswith("w")
                   for s in st_w["sections"]),
               json.dumps([(s["id"], s["size"]) for s in st_w["sections"]]))
        ck("row: nothing is hidden and no tile geometry was written",
           all(s["visible"] and not s["inline"]["position"] for s in st_r["sections"]),
           json.dumps([(s["id"], s["cls"], s["inline"]) for s in st_r["sections"]]))

        # --- open Settings and switch to desktop ---------------------------
        print("\n=== switching to desktop via the real Settings control")
        print("   ", script(base, sid, SPAWN, ["settings"]))
        st = wait_for(base, sid, PROBE, lambda v: v.get("sections"), "a window to open")
        # ⭐⭐ The picker's SHAPE, which is the operator's settings complaint:
        # *"make it more like each option just has a little description of what
        # it is, not some constant thing"* — and *"how slots work is irrelevant
        # if I'm using a scrolling column, so why would we have it there?"*
        # Three claims: one row per mode, every row carries its own line, and
        # the constant explainer that used to sit under the group is gone.
        pk = script(base, sid, MODE_PICKER)
        print("   picker:", json.dumps(pk))
        ck("⭐ every windowing mode is a row you can pick",
           isinstance(pk, dict) and pk.get("count", 0) >= 3
           and {"stack", "desktop", "tiled"} <= set(pk.get("values") or []),
           json.dumps(pk))
        ck("⭐⭐ every mode carries its OWN description, on its own row",
           isinstance(pk, dict) and pk.get("described")
           and all(d["len"] > 20 for d in pk["described"]),
           json.dumps(pk.get("described") if isinstance(pk, dict) else pk))
        ck("⭐ and the constant 'How slots work' block is gone from the card",
           isinstance(pk, dict) and pk.get("explainers") == 0, json.dumps(pk))
        ck("exactly one mode is checked in each picker — the one in force",
           isinstance(pk, dict) and pk.get("groups", 0) >= 1
           and all(n == 1 for n in pk.get("checkedPerGroup") or [0]),
           json.dumps({"groups": pk.get("groups"),
                       "perGroup": pk.get("checkedPerGroup"),
                       "checked": pk.get("checked")} if isinstance(pk, dict) else pk))

        r = script(base, sid, SET_MODE, ["desktop"])
        print("   ", r)
        ck("the mode picker exists in Settings", not str(r).startswith("no mode"), str(r))
        st = wait_for(base, sid, PROBE, lambda v: v.get("layout") == "solo",
                      "the root to carry data-layout=solo")

        # --- the three things that were broken -----------------------------
        print("\n=== solo layout (one window at a time)")
        ck("the two axes are both written", st["bar"] == "task"
           and st["hostLayout"] == "solo" and st["hostBar"] == "task",
           f"root={st['layout']}/{st['bar']} host={st['hostLayout']}/{st['hostBar']}")
        ck("the shell stacks (column, not row)", st["flexDirection"] == "column",
           st["flexDirection"])
        ck("⭐ the side palette is GONE", not st["palette"]["visible"],
           f"display={st['palette']['display']} w={st['palette']['w']}")
        ck("the taskbar is visible", st["taskbar"]["visible"], json.dumps(st["taskbar"]))
        tb, ar, vp = st["taskbar"], st["area"], st["viewport"]
        ck("⭐ the taskbar is at the BOTTOM, not the right",
           tb["y"] > ar["y"] and tb["y"] + tb["h"] >= vp["h"] - 4,
           f"taskbar.y={tb['y']} area.y={ar['y']} bottom={tb['y']+tb['h']} vp.h={vp['h']}")
        # Against the SHELL's width, not the viewport: #dom-layer is inset a
        # few px by the page frame in every mode, so the viewport was the wrong
        # denominator.
        ck("the taskbar spans the shell's full width", tb["w"] >= ar["w"] - 2,
           f"taskbar.w={tb['w']} area.w={ar['w']} vp.w={vp['w']}")
        ck("the start button is in the taskbar", st["start"] and st["start"]["visible"],
           json.dumps(st["start"]))
        ck("a taskbar button exists for the open window", len(st["tbWins"]) >= 1,
           json.dumps(st["tbWins"]))
        # ⭐ The padding complaint: the pane must not overflow the viewport and
        # the taskbar must reach the real bottom edge, not a 4px card inset.
        ck("⭐ nothing overflows the viewport",
           st["host"]["y"] + st["host"]["h"] <= vp["h"]
           and tb["y"] + tb["h"] <= vp["h"],
           f"host.bottom={st['host']['y']+st['host']['h']} "
           f"taskbar.bottom={tb['y']+tb['h']} vp.h={vp['h']}")
        ck("⭐ the desktop is edge to edge (no card inset)",
           st["host"]["x"] == 0 and st["host"]["w"] == vp["w"],
           f"host.x={st['host']['x']} host.w={st['host']['w']} vp.w={vp['w']}")
        ck("the taskbar sits ON the bottom edge",
           tb["y"] + tb["h"] >= vp["h"] - 1,
           f"taskbar.bottom={tb['y']+tb['h']} vp.h={vp['h']}")
        ck("⭐ the dead resize grip is gone",
           st["grip"] is None or not st["grip"]["visible"],
           json.dumps(st["grip"]))
        ck("⭐ the header button is MINIMIZE, not maximize",
           st["surfaceBtn"] and st["surfaceBtn"]["glyph"] == "\u2581",
           json.dumps(st["surfaceBtn"]))

        # --- the start button IS the menu ----------------------------------
        print("\n=== the start button opens the palette as a popup")
        print("   ", script(base, sid, CLICK, [".tb-start"]))
        st2 = wait_for(base, sid, PROBE, lambda v: v.get("menuOpen") is True,
                       "the menu to open")
        ck("⭐ the start button reveals the palette", st2["palette"]["visible"],
           f"display={st2['palette']['display']} w={st2['palette']['w']}")
        p = st2["palette"]
        ck("the palette floats above the taskbar, not beside it",
           p["x"] < 50 and p["y"] + p["h"] <= st2["taskbar"]["y"] + 2,
           f"palette bottom={p['y']+p['h']} taskbar.y={st2['taskbar']['y']}")
        ck("the start menu has no duplicate Open Windows list",
           not st2["paletteWindows"]["visible"], st2["paletteWindows"]["display"])

        print("\n=== clicking the desktop dismisses it")
        print("   ", script(base, sid, CLICK, [".window-area"]))
        st3 = wait_for(base, sid, PROBE, lambda v: v.get("menuOpen") is False,
                       "the menu to close")
        ck("the menu closes again", not st3["palette"]["visible"],
           st3["palette"]["display"])

        # --- minimize / restore --------------------------------------------
        print("\n=== the taskbar button minimizes and restores")
        before = [s for s in st3["sections"] if s["visible"]]
        ck("exactly one window is visible in desktop mode", len(before) == 1,
           json.dumps(st3["sections"]))
        # ⚠ **The CURRENT window's button, not the first one.** Clicking any
        # other button is "show that one instead", so a probe that took
        # `tbWins[0]` only minimized anything while exactly one window was open
        # — and then read as a product defect the moment a phase before it left
        # a second window behind (measured, 2026-10-27). The taskbar's own
        # `current` flag is the answer, the same way the app phase below asks.
        wid = next((w["id"] for w in st3["tbWins"] if w["current"]),
                   st3["tbWins"][0]["id"])
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{wid}']"]))
        st4 = wait_for(base, sid, PROBE,
                       lambda v: all(not s["visible"] for s in v.get("sections", [{}])),
                       "the window to minimize")
        ck("⭐ clicking the current button minimizes it",
           all(not s["visible"] for s in st4["sections"])
           and all("hidden" in s["cls"] for s in st4["sections"]),
           json.dumps(st4["sections"]))
        ck("the taskbar button survives being minimized", len(st4["tbWins"]) >= 1)
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{wid}']"]))
        st5 = wait_for(base, sid, PROBE,
                       lambda v: any(s["visible"] for s in v.get("sections", [])),
                       "the window to restore")
        ck("clicking it again restores it", any(s["visible"] for s in st5["sections"]),
           json.dumps(st5["sections"]))

        # --- the header's minimize button -----------------------------------
        print("\n=== the header button minimizes too")
        print("   ", script(base, sid, CLICK, [".window header .winctl"]))
        st5b = wait_for(base, sid, PROBE,
                        lambda v: all(not s["visible"] for s in v.get("sections", [{}])),
                        "the header minimize to take effect")
        ck("⭐ the header button minimizes the window",
           all(not s["visible"] for s in st5b["sections"]), json.dumps(st5b["sections"]))
        # ⭐⭐ B-36: minimizing the last window used to leave a BLANK surface —
        # windows were still open, so the hint was withheld, and the backdrop
        # draws nothing at all. The operator reported it in those words.
        ck("⭐⭐ B-36: minimizing the last window shows the backdrop, not a void",
           st5b["emptyState"] is not None and st5b["emptyState"]["box"]["visible"],
           json.dumps(st5b["emptyState"]))
        # …and it must NOT claim "No windows open", because there are. That is
        # the lie B-36 said a one-line condition fix would ship.
        ck("⭐⭐ B-36: and it does not claim 'No windows open' — because they are",
           st5b["emptyState"] is not None
           and st5b["emptyState"]["variant"] == "minimized"
           and "No windows open" not in st5b["emptyState"]["text"],
           json.dumps(st5b["emptyState"]))
        # Restore for the switch-back phase.
        script(base, sid, CLICK, [f".tb-win[data-instance='{wid}']"])
        wait_for(base, sid, PROBE, lambda v: any(s["visible"] for s in v.get("sections", [])),
                 "restore before switching back")

        # --- ⭐ an app mounts, and survives being minimized ------------------
        # The operator reported apps not loading. This asks the question
        # directly, with the one app a `demo-apps` build bakes.
        print("\n=== an app mounts in desktop mode and survives a minimize")
        # ⚠ Wait for ONE MORE than there are, not for a fixed count. `>= 2` was
        # already true the moment another phase left a second window open, so
        # the calculator was clicked before the Apps window existed and the
        # failure read as *the app did not mount* (measured, 2026-10-27).
        n_before_apps = len(script(base, sid, PROBE)["sections"])
        print("   ", script(base, sid, SPAWN, ["apps"]))
        wait_for(base, sid, PROBE,
                 lambda v: len(v.get("sections", [])) > n_before_apps,
                 "the Apps window to open")
        print("   ", script(base, sid, LAUNCH_AND_TAG, ["calculator"]))
        import time as _t
        _t.sleep(3)
        tag = None
        fr = script(base, sid, TAG_FRAME)
        ck("⭐ the app's iframe mounted", isinstance(fr, dict) and fr.get("found"),
           json.dumps(fr))
        if isinstance(fr, dict) and fr.get("found"):
            ck("⭐ the app frame has real size in desktop mode",
               fr["w"] > 200 and fr["h"] > 200,
               f"{fr['w']}x{fr['h']}")
            tag = fr["tag"]
            # ⚠ Record WHICH window is current before minimizing. `sections` is
            # DOM order and sections are PREPENDED, so index -1 is the OLDEST
            # window — restoring that one leaves the app still hidden and reads
            # as a product bug. The taskbar's `current` flag is the answer.
            cur_before = next((w["id"] for w in script(base, sid, PROBE)["tbWins"]
                               if w["current"]), None)
            ck("the app window is the current one before minimizing",
               cur_before is not None, f"current={cur_before}")
            # Minimize via the header, then restore that same window.
            script(base, sid, CLICK, [".window header .winctl"])
            _t.sleep(1)
            script(base, sid, CLICK, [f".tb-win[data-instance='{cur_before}']"])
            _t.sleep(2)
            fr2 = script(base, sid, TAG_FRAME)
            ck("⭐⭐ the SAME iframe element survived minimize+restore",
               isinstance(fr2, dict) and fr2.get("tag") == tag,
               f"before={tag} after={fr2.get('tag') if isinstance(fr2, dict) else fr2}")
            ck("the restored frame still has size",
               isinstance(fr2, dict) and fr2.get("w", 0) > 200,
               json.dumps(fr2))

        # --- ⭐ tiled: every window at once, in a computed arrangement -------
        # The layout itself is a pure function with its own native gates
        # (`crate::tiling`, 23 tests). What NO native test can reach is whether
        # those fractions became real boxes on a real surface — which is the
        # exact blindness that let six desktop-mode defects ship green.
        print("\n=== tiled mode: the arrangement reaches the screen")
        script(base, sid, SET_MODE, ["tiled"])
        st7 = wait_for(base, sid, PROBE, lambda v: v.get("layout") == "parcel",
                       "the root to carry data-layout=parcel")
        # Spawn order, which is what the layout and the taskbar are both keyed
        # to. NOT DOM order.
        def tiles(st):
            """The tiles **in the taskbar's own order**, which is the order
            every claim below names.

            ⚠⚠ This used to sort by instance id — spawn order — and that was
            only right while spawn order was the only order the surface had.
            Where a new window appears is a preference now
            (`crate::window_order`), and under its default the taskbar, the
            column and the tiles are all NEWEST FIRST; a gate that sorted by id
            was asserting the preference had no effect, and failed on a correct
            layout the day one arrived. The invariant worth holding is the one
            the check is named after — *the second taskbar button and the second
            tile are the same window* — so read the bar and use its sequence.

            Falls back to id order where there is no taskbar (the scrolling
            layouts), which is the only state in which no bar order exists.
            """
            vis = [s for s in st["sections"] if s["visible"]]
            bar = [w["id"] for w in st.get("tbWins") or []]
            if not bar:
                return sorted(vis, key=lambda s: int(s["id"]))
            rank = {wid: i for i, wid in enumerate(bar)}
            return sorted(vis, key=lambda s: rank.get(s["id"], len(rank)))

        tl = tiles(st7)
        ck("tiled: every open window is visible at once", len(tl) >= 2
           and not any("hidden" in s["cls"] for s in st7["sections"]),
           json.dumps([(s["id"], s["cls"]) for s in st7["sections"]]))
        ck("tiled: the shell stacks and the palette is a popup",
           st7["flexDirection"] == "column" and not st7["palette"]["visible"],
           f"flex={st7['flexDirection']} palette={st7['palette']['display']}")
        ck("tiled: the taskbar is along the bottom", st7["taskbar"]["visible"]
           and st7["taskbar"]["y"] + st7["taskbar"]["h"] >= st7["viewport"]["h"] - 1,
           json.dumps(st7["taskbar"]))
        ck("tiled: the dead resize grip is gone",
           st7["grip"] is None or not st7["grip"]["visible"], json.dumps(st7["grip"]))

        def cycle_to(want, tries=5):
            """Press the arrangement button until the desk is in `want`.

            ⚠ **A phase that needs a known layout has to ESTABLISH one.** The
            sliver phase below used to drag whatever boundary happened to be
            leftmost after the drag-and-keyboard phase before it — and that
            phase settles asynchronously (every handler ends in a
            `requestAnimationFrame`), so the geometry it inherited differed
            between runs. One run read a boundary at 265 px, the next at 280,
            and the drag then landed on the far side of its own clamp: a flake
            that reads exactly like a product defect in the drag.
            """
            # ⚠ **At least one click, always.** The first version returned
            # early when the STORED preset already matched — and a stored preset
            # is not a layout: after a hand split the button says `Columns`
            # while the desk is the operator's own parcel, so the phase went on
            # to drag a boundary of a layout it had not established. Only
            # pressing the button applies an arrangement.
            import time as _t
            for _ in range(tries):
                script(base, sid, CLICK, [".tb-tile"])
                _t.sleep(0.5)
                st = script(base, sid, PROBE)
                if (st.get("tbTile") or {}).get("preset") == want:
                    return st
            return script(base, sid, PROBE)

        def reading_order(t):
            """Do the tiles follow spawn order in READING order — along a row,
            then down to the next one?

            ⚠ This replaced *"the coordinate `axis` ascends"*, which was only
            ever true of the arrangements that are one row or one column. With
            four windows `main-left` puts three tiles at the SAME x (they are a
            stacked side column) and `grid` resets x on every row, so the old
            claim failed on a correct layout as soon as a phase before it left
            an extra window open — a gate that depended on the window count
            without saying so (measured, 2026-10-27).

            The claim that is actually wanted is *identity*, not geometry: the
            second taskbar button and the second tile have to be the same
            window. In reading order that is exactly this.
            """
            for a, b in zip(t, t[1:]):
                if b["y"] > a["y"] + 4:              # the next row down
                    continue
                if abs(a["y"] - b["y"]) <= 4 and b["x"] > a["x"] + 4:
                    continue                          # further along this row
                return False
            return True

        def geometry_checks(label, st, axis):
            """Shared for every preset: real boxes, no overlap, inside the area,
            and the tiles in spawn order follow reading order.

            `axis` is kept in the signature because the per-preset claims after
            each call still name one, and a caller reading them together should
            see the same word.
            """
            t, ar = tiles(st), st["area"]
            ck(f"{label}: every tile has real size",
               all(s["w"] > 80 and s["h"] > 80 for s in t),
               json.dumps([(s["id"], s["w"], s["h"]) for s in t]))
            ck(f"{label}: no two tiles overlap", all(
                not (a["x"] < b["x"] + b["w"] - 1 and b["x"] < a["x"] + a["w"] - 1
                     and a["y"] < b["y"] + b["h"] - 1 and b["y"] < a["y"] + a["h"] - 1)
                for i, a in enumerate(t) for b in t[i + 1:]),
               json.dumps([(s["id"], s["x"], s["y"], s["w"], s["h"]) for s in t]))
            ck(f"{label}: no tile leaves the window area", all(
                s["x"] >= ar["x"] - 1 and s["y"] >= ar["y"] - 1
                and s["x"] + s["w"] <= ar["x"] + ar["w"] + 1
                and s["y"] + s["h"] <= ar["y"] + ar["h"] + 1 for s in t),
               f"area={json.dumps(ar)} tiles={json.dumps([(s['x'], s['y'], s['w'], s['h']) for s in t])}")
            ck(f"⭐ {label}: the tiles follow the taskbar's order, reading along {axis}",
               reading_order(t),
               json.dumps([(s["id"], s["x"], s["y"]) for s in t]))
            ck(f"{label}: the tiles are a `sized` window, not a column entry",
               all(s["size"] == "tile" and s["inline"]["position"] == "absolute" for s in t),
               json.dumps([(s["id"], s["size"], s["inline"]) for s in t]))

        geometry_checks("columns", st7, "x")
        tl = tiles(st7)
        ck("⭐ columns: the tiles are equal width and full height",
           abs(tl[0]["w"] - tl[-1]["w"]) <= 2
           and all(abs(s["h"] - st7["area"]["h"]) <= 8 for s in tl),
           json.dumps([(s["w"], s["h"]) for s in tl]) + f" area={json.dumps(st7['area'])}")
        ck("⭐ columns: together they span the surface",
           abs((tl[-1]["x"] + tl[-1]["w"]) - (st7["area"]["x"] + st7["area"]["w"])) <= 4,
           f"last right edge={tl[-1]['x']+tl[-1]['w']} area right={st7['area']['x']+st7['area']['w']}")

        # --- the taskbar's arrangement button cycles ------------------------
        print("\n=== the arrangement button cycles through the presets")
        ck("⭐ tiled: the taskbar has an arrangement button",
           st7["tbTile"] is not None and st7["tbTile"]["box"]["visible"],
           json.dumps(st7["tbTile"]))
        ck("the button names the arrangement in force",
           st7["tbTile"] and st7["tbTile"]["preset"] == "columns",
           json.dumps(st7["tbTile"]))
        print("   ", script(base, sid, CLICK, [".tb-tile"]))
        st8 = wait_for(base, sid, PROBE,
                       lambda v: (v.get("tbTile") or {}).get("preset") == "rows",
                       "the arrangement to become rows")
        ck("⭐⭐ clicking it changes the arrangement on screen",
           st8["tbTile"]["preset"] == "rows", json.dumps(st8["tbTile"]))
        geometry_checks("rows", st8, "y")
        rw = tiles(st8)
        ck("⭐ rows: the tiles are full width and stacked",
           all(abs(s["w"] - st8["area"]["w"]) <= 8 for s in rw)
           and abs(rw[0]["h"] - rw[-1]["h"]) <= 2,
           json.dumps([(s["w"], s["h"]) for s in rw]))
        print("   ", script(base, sid, CLICK, [".tb-tile"]))
        st9 = wait_for(base, sid, PROBE,
                       lambda v: (v.get("tbTile") or {}).get("preset") == "main-left",
                       "the arrangement to become main-left")
        geometry_checks("main-left", st9, "x")
        ml = tiles(st9)
        ck("⭐ main-left: the first window is the wide one, full height",
           ml[0]["w"] > ml[1]["w"] and abs(ml[0]["h"] - st9["area"]["h"]) <= 8,
           json.dumps([(s["id"], s["w"], s["h"]) for s in ml]))
        print("   ", script(base, sid, CLICK, [".tb-tile"]))
        st10 = wait_for(base, sid, PROBE,
                        lambda v: (v.get("tbTile") or {}).get("preset") == "grid",
                        "the arrangement to become grid")
        geometry_checks("grid", st10, "x")
        print("   ", script(base, sid, CLICK, [".tb-tile"]))
        st11 = wait_for(base, sid, PROBE,
                        lambda v: (v.get("tbTile") or {}).get("preset") == "columns",
                        "the cycle to wrap back to columns")
        ck("⭐ the cycle wraps round to where it started",
           st11["tbTile"]["preset"] == "columns", json.dumps(st11["tbTile"]))

        # --- the app survives the arrangement ------------------------------
        # Same question desktop mode's minimize phase asks, and the same answer
        # it needs: a mode switch must never reparent or rebuild a section, or
        # the running app in it restarts.
        fr3 = script(base, sid, TAG_FRAME)
        if tag and isinstance(fr3, dict) and fr3.get("found"):
            ck("⭐⭐ the app's iframe survived four arrangement changes",
               fr3.get("tag") == tag, f"before={tag} after={fr3.get('tag')}")
            ck("the app frame still has real size in a tile",
               fr3.get("w", 0) > 150 and fr3.get("h", 0) > 150,
               f"{fr3.get('w')}x{fr3.get('h')}")

        # --- ⭐⭐ AUTHORING A PARCEL: the thing nobody else ships ------------
        # DESIGN-2026-10-26-b §1.4: i3 structurally cannot hold an empty slot
        # and KWin/FancyZones cannot fill one automatically. This phase is the
        # pairing, end to end, in a real engine: split a tile by hand → an
        # EMPTY slot with a real box appears → a new window FILLS it → Reset
        # puts the named arrangement back.
        print("\n=== authoring a parcel by hand")
        st12 = script(base, sid, PROBE)
        before_n = len([x for x in st12["sections"] if x["visible"]])
        ck("every tile knows which slot it is in",
           all(x["slot"] is not None for x in st12["sections"] if x["visible"]),
           json.dumps([(x["id"], x["slot"]) for x in st12["sections"]]))
        ck("a clean desk has no empty slots", st12["slots"] == [],
           json.dumps(st12["slots"]))
        # ⭐⭐ **B-40: the bar has ONE state.** `Reset layout` used to take this
        # button's place once a hidden `authored` bit flipped, which was the only
        # indication anywhere that opening a window had started doing something
        # different. There is no bit to show now — the button names the
        # arrangement and applies it, every time — so the claim is that the
        # attribute which carried that state is gone and stays gone.
        ck("⭐ the arrangement button has one state — no `authored` flag on it",
           st12["tbTile"] and not st12["tbTile"]["authored"]
           and st12["tbTile"]["preset"] == "columns", json.dumps(st12["tbTile"]))

        # ⭐ Reachability FIRST. A `display: none` arrow clicks fine and proves
        # nothing; this asserts the CSS reveal actually happens.
        rv = script(base, sid, REVEAL_ARROWS, ['.window[data-slot="0"] .split-strip'])
        print("   reveal:", json.dumps(rv))
        ck("⭐⭐ the ⊞ toggle REVEALS the four arrows (not display:none)",
           isinstance(rv, dict) and rv.get("reachable") and rv.get("count") == 4,
           json.dumps(rv))

        # ⭐⭐⭐ **CAN A MOUSE GET THERE?** — the operator's report, and the one
        # thing every check above is blind to: the panel could not be clicked,
        # because crossing the small gap between the toggle and the panel made
        # it disappear unless the pointer somehow jumped the gap.
        #
        # `REVEAL_ARROWS` focuses and clicks, which is the keyboard/touch path;
        # with a mouse you HOVER the `⊞` and then travel to an arrow, and the
        # travel is where a gap between the two boxes loses the hover and
        # collapses the panel. So this walks a real pointer the whole way and
        # then asks the only question that settles it: WHAT IS PAINTED AT THE
        # ARROW'S CENTRE — because a collapsed panel still reports a box.
        #
        # ⚠ The blur is load-bearing: the press latches the panel open through
        # `:focus-within` (the other half of the fix), and a latched panel would
        # make this pass with any gap at all.
        sg0 = script(base, sid, STRIP_GEOM, ['.window[data-slot="0"] .split-strip', True])
        print("   strip:", json.dumps(sg0))
        if isinstance(sg0, dict) and sg0.get("toggle"):
            tg = sg0["toggle"]
            # Hover the toggle, read where the arrows actually are, then walk.
            actions_hover(base, sid, [(tg["cx"], tg["cy"])])
            sg1 = script(base, sid, STRIP_GEOM, ['.window[data-slot="0"] .split-strip', False])
            ck("⭐ hovering ⊞ alone reveals the panel — no click needed",
               bool(sg1.get("panel")) and sg1["panel"]["visible"]
               and len(sg1.get("arrows", [])) == 4,
               json.dumps({"panel": sg1.get("panel"), "n": len(sg1.get("arrows", []))}))
            # ⭐ The gap, named and measured. `<= 0` means the two boxes touch
            # (or overlap); anything positive is dead pixels between them.
            ck("⭐⭐ there is NO DEAD GAP between ⊞ and the panel it reveals",
               sg1.get("gap") is not None and sg1["gap"] <= 0,
               f"gap = {sg1.get('gap')}px between the toggle and the arrows")
            # The nearest arrow is the one a hand reaches first: the panel opens
            # leftward, so that is its trailing (right-most) child.
            near = max(sg1.get("arrows", []), key=lambda a: a["x"], default=None)
            if near:
                actions_hover(base, sid, [(tg["cx"], tg["cy"]), (near["cx"], near["cy"])])
                at = script(base, sid, HIT, [near["cx"], near["cy"]])
                ck("⭐⭐⭐ travelling from ⊞ to an arrow with the POINTER lands ON the arrow",
                   isinstance(at, dict) and "split-arrow" in str(at.get("hit", "")),
                   f"aimed at the {near['dir']} arrow at ({near['cx']},{near['cy']}), "
                   f"hit {json.dumps(at)}")
                # …and it is still a real target when you get there. 22px is the
                # header's own button height; an 17px glyph box is an arrow you
                # aim at rather than press.
                ck("the arrows are header-sized targets, not glyph-sized ones",
                   all(a["w"] >= 20 and a["h"] >= 20 for a in sg1["arrows"]),
                   json.dumps([(a["dir"], a["w"], a["h"]) for a in sg1["arrows"]]))
            # ⭐ The latch: press ⊞ **with a real pointer**, take the pointer
            # right off the window, and the panel is still up. That is what
            # makes the control usable on a trackpad — and it is
            # `:focus-within`, so there is still no open/closed state in Rust.
            #
            # ⚠⚠ **This gate cannot falsify the explicit `focus()` call in
            # `build_split_strip`, and saying so is the point.** Firefox on
            # Linux focuses a `<button>` on a native press by itself, so the
            # latch would hold here with that line deleted. The line is for
            # Safari and Firefox-on-macOS, which do NOT — i.e. for engines this
            # rig has no access to. What this check does cover is the latch
            # being real on the engine we can drive, and `REVEAL_ARROWS` is
            # deliberately NOT used: it calls `focus()` from the probe, so it
            # would be testing the probe.
            actions_click(base, sid, tg["cx"], tg["cy"])
            actions_hover(base, sid, [(tg["cx"], tg["cy"]), (tg["cx"], tg["cy"] + 180)])
            sg2 = script(base, sid, STRIP_GEOM, ['.window[data-slot="0"] .split-strip', False])
            ck("⭐⭐ a PRESS latches the panel open after the pointer leaves",
               bool(sg2.get("panel")) and sg2["panel"]["visible"],
               json.dumps({"panel": sg2.get("panel"), "focus": sg2.get("focused")}))

        print("   ", script(base, sid, CLICK,
                            ['.window[data-slot="0"] .split-arrow[data-dir="right"]']))
        # ⚠ `settle`, not `wait_for`, and a falsification is what earned it: with
        # a per-frame generator put back (B-40's mechanism), the split is undone
        # within 16 ms and this timed out — aborting the suite with *"timed out
        # waiting for a split to produce one empty slot"* and skipping the 60
        # checks after it. The headline claim of this phase has to be reported
        # BY NAME with what was actually on screen.
        st13 = settle(base, sid, PROBE, lambda v: len(v.get("slots", [])) == 1,
                      tries=16)
        ck("⭐⭐ splitting a tile produces an EMPTY SLOT that is really there",
           len(st13["slots"]) == 1 and st13["slots"][0]["visible"]
           and st13["slots"][0]["w"] > 40 and st13["slots"][0]["h"] > 40,
           json.dumps(st13["slots"]))
        ck("the empty slot offers the next action and the way back out (S5)",
           st13["slots"][0]["hasOpen"] and st13["slots"][0]["hasRemove"]
           and st13["slots"][0]["arrows"] == 4,
           json.dumps(st13["slots"][0]))
        # The other side of the no-dead-`×` claim below: on a DIVIDED desk the
        # removal is allowed, so the button is there — exactly one of them.
        ck("…and the `×` is drawn where it CAN work — one slot, one button",
           st13["removeBtns"] == 1, f"slot-remove buttons = {st13['removeBtns']}")
        # ⭐ The operator's correction, as a geometric claim: removing a slot
        # belongs in its top-right corner, not in the middle of the card.
        # `hasRemove` above was already true before the move, so only
        # a position check can tell the two layouts apart.
        sl0, rb = st13["slots"][0], st13["slots"][0]["removeBox"]
        ck("⭐ `×` removes the slot from its TOP-RIGHT CORNER, not mid-card",
           rb is not None and rb["visible"]
           and abs((rb["x"] + rb["w"]) - (sl0["x"] + sl0["w"])) <= 12
           and abs(rb["y"] - sl0["y"]) <= 12,
           f"slot={json.dumps(sl0)} remove={json.dumps(rb)}")
        # ⭐⭐ **The SAME box, not just the same corner** — the operator's second
        # correction: *"you made the remove slot a different format than the X,
        # it's like a smaller X, it's not the same inset."* Two glyphs that both
        # mean *dismiss this* at two sizes and two insets read as two different
        # controls. Measured against the real window close button, including its
        # offset from its own box's corner, so a change to either rule fails.
        cb = st13.get("closeBtn")
        if cb and cb["box"] and cb["owner"] and rb:
            w_in = (cb["owner"]["x"] + cb["owner"]["w"] - (cb["box"]["x"] + cb["box"]["w"]),
                    cb["box"]["y"] - cb["owner"]["y"])
            s_in = (sl0["x"] + sl0["w"] - (rb["x"] + rb["w"]), rb["y"] - sl0["y"])
            ck("⭐⭐ the slot's `×` is the SAME SIZE and the SAME INSET as a window's `×`",
               rb["w"] == cb["box"]["w"] and rb["h"] == cb["box"]["h"]
               and abs(w_in[0] - s_in[0]) <= 1 and abs(w_in[1] - s_in[1]) <= 1,
               f"window ×={cb['box']['w']}x{cb['box']['h']} inset={w_in}  "
               f"slot ×={rb['w']}x{rb['h']} inset={s_in}")
        ck("the empty slot is the focused one — where the next window goes",
           st13["slots"][0]["focus"], json.dumps(st13["slots"][0]))
        ck("⭐ splitting changes nothing about the bar — there is no mode to announce",
           st13["tbTile"] and not st13["tbTile"]["authored"]
           and st13["tbTile"]["preset"] == "columns", json.dumps(st13["tbTile"]))
        ck("no window was closed, hidden or moved by the split",
           len([x for x in st13["sections"] if x["visible"]]) == before_n,
           json.dumps([(x["id"], x["visible"], x["slot"]) for x in st13["sections"]]))
        # The empty slot and the tiles together still cover the surface — the
        # native gate proves it in fractions, this proves it in pixels.
        occupied = [x for x in st13["sections"] if x["visible"]]
        ar = st13["area"]
        covered = sum(x["w"] * x["h"] for x in occupied) + sum(
            sl["w"] * sl["h"] for sl in st13["slots"])
        ck("⭐ the tiles AND the empty slot cover the surface (within the gaps)",
           covered > 0.88 * ar["w"] * ar["h"],
           f"covered={covered} area={ar['w'] * ar['h']}")
        ck("the empty slot overlaps no window", all(
            not (sl["x"] < x["x"] + x["w"] - 2 and x["x"] < sl["x"] + sl["w"] - 2
                 and sl["y"] < x["y"] + x["h"] - 2 and x["y"] < sl["y"] + sl["h"] - 2)
            for sl in st13["slots"] for x in occupied),
           json.dumps(st13["slots"]) + " vs " + json.dumps(
               [(x["x"], x["y"], x["w"], x["h"]) for x in occupied]))

        # ⭐ AUTOMATIC FILL — the half KWin and FancyZones do not have.
        print("\n=== a new window FILLS the slot (no drag)")
        print("   ", script(base, sid, CLICK, ['.slot-empty [data-field="slot-open"]']))
        st14 = wait_for(base, sid, PROBE, lambda v: v.get("menuOpen") is True,
                        "the start menu to open from the empty slot")
        ck("`Open a window here` opens the menu", st14["menuOpen"] is True)
        print("   ", script(base, sid, SPAWN, ["event log"]))
        st15 = wait_for(base, sid, PROBE, lambda v: len(v.get("slots", [])) == 0,
                        "the new window to fill the empty slot")
        ck("⭐⭐ the window opened straight INTO the slot — no drag, no menu",
           len(st15["slots"]) == 0
           and len([x for x in st15["sections"] if x["visible"]]) == before_n + 1,
           json.dumps([(x["id"], x["slot"], x["visible"]) for x in st15["sections"]]))
        ck("nothing is parked — every window has a slot",
           not any(w["parked"] for w in st15["tbWins"]),
           json.dumps(st15["tbWins"]))

        # ⭐ PARKING: one more window than there are slots.
        print("\n=== one window too many parks, visibly, and comes back")
        print("   ", script(base, sid, SPAWN, ["storage"]))
        st16 = wait_for(base, sid, PROBE,
                        lambda v: any(w["parked"] for w in v.get("tbWins", [])),
                        "a window to be parked")
        ck("⭐ a window with nowhere to go PARKS, and the bar says so",
           sum(1 for w in st16["tbWins"] if w["parked"]) == 1,
           json.dumps(st16["tbWins"]))
        # ⭐⭐ Rule 0's descendant: the window you just OPENED must be the one
        # you can see. A new window opening straight into the parked state
        # reads as "the app failed to load" — this repo measured that once
        # already, with the frame at 0x0 inside a `display: none` section.
        newest = str(max(int(x["id"]) for x in st16["sections"] if x["id"]))
        ck("⭐⭐ the window that just OPENED is the one on screen, not the parked one",
           not next(w for w in st16["tbWins"] if w["id"] == newest)["parked"],
           f"newest={newest} bar={json.dumps(st16['tbWins'])}")
        ck("a parked window is hidden, not removed — its section still exists",
           len(st16["sections"]) == before_n + 2,
           json.dumps([(x["id"], x["cls"]) for x in st16["sections"]]))
        parked_id = next(w["id"] for w in st16["tbWins"] if w["parked"])
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{parked_id}']"]))
        st17 = wait_for(base, sid, PROBE,
                        lambda v: not any(w["parked"] and w["id"] == parked_id
                                          for w in v.get("tbWins", [])),
                        "the parked window to come back")
        ck("⭐⭐ clicking a parked window puts it in the focused slot",
           any(x["id"] == parked_id and x["visible"] for x in st17["sections"]),
           json.dumps([(x["id"], x["visible"], x["slot"]) for x in st17["sections"]]))
        ck("…and exactly one window took its place in the bar",
           sum(1 for w in st17["tbWins"] if w["parked"]) == 1,
           json.dumps(st17["tbWins"]))

        # --- ⭐⭐ DRAGGING A BOUNDARY (§5.4) ---------------------------------
        # The operator's loudest complaint about the first version: split
        # panels had no way to move their boundaries, only equal shares, and a
        # person must be able to adjust them.
        #
        # ⚠ Three separate claims, and they fail for different reasons:
        #   1. the handle is ON TOP (hit-tested) — a handle under a tile passes
        #      every DOM check and cannot be grabbed;
        #   2. a REAL pointer drag moves the line, and moves only its two
        #      neighbours;
        #   3. the handle ELEMENT survives its own drag — if it were rebuilt
        #      under the pointer the gesture would end on the first move.
        print("\n=== dragging a boundary resizes two tiles and nothing else")
        st19 = script(base, sid, PROBE)
        tags = script(base, sid, TAG_DIVIDERS)
        print("   handles:", json.dumps(tags))
        occ19 = sorted([x for x in st19["sections"] if x["visible"]],
                       key=lambda s: (s["x"], s["y"]))
        ck("⭐ every line between two tiles has a handle",
           len(st19["dividers"]) == len(occ19) + len(st19["slots"]) - 1,
           f"handles={len(st19['dividers'])} tiles={len(occ19)} "
           f"slots={len(st19['slots'])}: {json.dumps(st19['dividers'])}")
        # ⚠ A FOCUSABLE `role="separator"` is a splitter: ARIA requires a
        # value, and without one a screen reader announces a separator with no
        # position while the arrow keys silently move it.
        ck("every handle has a real box, a role, an accessible name and a reported value",
           all(d["visible"] and d["role"] == "separator" and d["label"]
               and d["focusable"] == "0" and d["valuenow"]
               and 0 < int(d["valuenow"]) < 100 for d in st19["dividers"]),
           json.dumps(st19["dividers"]))
        ck("⭐⭐ every handle is ON TOP across its whole width — including the "
           "3px that overlap each tile",
           st19["dividers"] and all(d["onTop"] for d in st19["dividers"]),
           json.dumps([(d["key"], d["hits"]) for d in st19["dividers"]]))

        # ⭐⭐ **ONE RESIZE LANGUAGE, measured in the engine.** The operator, on
        # the two handles this app ships: they had two different styles for one
        # kind of bar; the boundary handle highlighted its whole bar where the
        # column grip shows a small highlight in the middle, and the grip's
        # style was the right one, which the later rewrite made worse.
        #
        # A native gate reads the stylesheet and proves one RULE names both
        # selectors; only an engine can say what is actually painted. Two
        # claims: the handle draws a centred pill, and its own 10px box paints
        # nothing (a background there is the full-bleed accent bar returning).
        ck("⭐⭐ a boundary handle draws a PILL, not a filled bar",
           all(d["pill"] and d["pill"]["content"] not in (None, "none")
               and d["pill"]["h"] == "3px" and d["pill"]["w"] != "0px"
               for d in st19["dividers"] if d["axis"] == "y")
           and all(d["pill"] and d["pill"]["w"] == "3px" and d["pill"]["h"] != "0px"
                   for d in st19["dividers"] if d["axis"] == "x"),
           json.dumps([(d["key"], d["axis"], d["pill"]) for d in st19["dividers"]]))
        ck("⭐ …and the handle's own box paints nothing",
           all((d["ownBg"] or "").replace(" ", "") in
               ("rgba(0,0,0,0)", "transparent", "")
               for d in st19["dividers"]),
           json.dumps([(d["key"], d["ownBg"]) for d in st19["dividers"]]))
        # ⭐⭐⭐ The claim in full: **the SAME pill as the scrolling column's
        # grip**, carried from that phase. Same size, same colour, same radius —
        # one control, two hosts. Compared on the `y` axis because that is the
        # grip's own (`x` is the same pill turned, which the native gate holds).
        #
        # ⚠ **It compares whichever axis is on screen, transposing when it has
        # to** — rather than looking for a `y` handle and quietly skipping.
        # This arrangement is `Columns`, so every boundary is `x`, and a check
        # written to need a `y` one would have been silently skipped here: a
        # check that does not run is a check that cannot fail.
        any_div = st19["dividers"][0] if st19["dividers"] else None
        if column_pill and any_div and any_div["pill"]:
            dp = any_div["pill"]
            want = ((column_pill["w"], column_pill["h"]) if any_div["axis"] == "y"
                    else (column_pill["h"], column_pill["w"]))
            ck("⭐⭐⭐ a boundary handle's pill is the SAME as the column grip's",
               (dp["w"], dp["h"]) == want and dp["bg"] == column_pill["bg"]
               and dp["radius"] == column_pill["radius"],
               f"grip={json.dumps(column_pill)} handle({any_div['axis']})="
               f"{json.dumps(dp)} wanted={want}")
        else:
            ck("⭐⭐⭐ a boundary handle's pill is the SAME as the column grip's",
               False, f"could not read both pills: grip={column_pill} "
                      f"handle={any_div['pill'] if any_div else None}")

        vertical = [d for d in st19["dividers"] if d["axis"] == "x"]
        if vertical:
            d0 = vertical[0]
            # ⚠ The tiles the line separates, found by **an edge that
            # coincides with it** — not by "the widest one to the right of it",
            # which is what the first version of this check did and why it
            # failed on a parcel with three unequal columns: the widest tile on
            # the right of the first boundary was the one two columns over,
            # which correctly did not move. A boundary's neighbours are the
            # tiles whose edge IS the boundary.
            def touching(tiles, at, side):
                return [x for x in tiles
                        if abs((x["x"] + x["w"] if side == "ends" else x["x"]) - at) <= 6]

            w_left = sum(x["w"] for x in touching(occ19, d0["cx"], "ends"))
            w_right = sum(x["w"] for x in touching(occ19, d0["cx"], "starts"))
            untouched = {x["id"]: (x["x"], x["w"]) for x in occ19
                         if x not in touching(occ19, d0["cx"], "ends")
                         and x not in touching(occ19, d0["cx"], "starts")}
            dx = 90
            actions_drag(base, sid, d0["cx"], d0["cy"], d0["cx"] + dx, d0["cy"])
            # ⚠ `settle`, not `wait_for`: a drag that does not move is the
            # headline defect of this phase, so it has to be reported BY NAME
            # with the numbers that were read. `wait_for` would abort the suite
            # and leave a 16-minute run saying only "timed out" — and that is
            # not a hypothetical, it is what the rebuild-always falsification
            # below produced on its first try.
            st20 = settle(
                base, sid, PROBE,
                lambda v: any(abs(d["cx"] - d0["cx"]) > 20
                              for d in v.get("dividers", []) if d["key"] == d0["key"]))
            moved = next((d for d in st20["dividers"] if d["key"] == d0["key"]), d0)
            ck("⭐⭐ a real pointer drag MOVED the boundary, roughly where it was dropped",
               abs((moved["cx"] - d0["cx"]) - dx) <= 25,
               f"wanted +{dx}px, got {moved['cx'] - d0['cx']}px")
            occ20 = sorted([x for x in st20["sections"] if x["visible"]],
                           key=lambda s: (s["x"], s["y"]))
            nl = sum(x["w"] for x in touching(occ20, moved["cx"], "ends"))
            nr = sum(x["w"] for x in touching(occ20, moved["cx"], "starts"))
            ck("the tile on the left grew and the one on the right shrank",
               nl > w_left + 20 and nr < w_right - 20,
               f"left {w_left}->{nl}  right {w_right}->{nr}")
            ck("the two together still span what they spanned",
               abs((nl + nr) - (w_left + w_right)) <= 12,
               f"{w_left}+{w_right}={w_left + w_right} vs {nl}+{nr}={nl + nr}")
            # ⭐⭐ The sharp claim, and the one the operator's *"nothing else
            # moves"* rests on: every tile that does NOT touch the line is
            # where it was, to the pixel.
            still = {x["id"]: (x["x"], x["w"]) for x in occ20}
            ck("⭐⭐ every tile that does not touch the line is untouched, to the pixel",
               all(still.get(i) == g for i, g in untouched.items()),
               f"before={json.dumps(untouched)} after="
               f"{json.dumps({i: still.get(i) for i in untouched})}")
            tags2 = script(base, sid, TAG_DIVIDERS)
            was = next((t["tag"] for t in tags if t["key"] == d0["key"]), None)
            now = next((t["tag"] for t in tags2 if t["key"] == d0["key"]), None)
            ck("⭐⭐ the handle ELEMENT survived its own drag (reconciled, not rebuilt)",
               was is not None and was == now, f"before={was} after={now}")
            ck("the drag shield came down on release — apps are clickable again",
               st20["dragShield"] and not st20["dragShield"]["on"],
               json.dumps(st20["dragShield"]))
            # ⭐ The keyboard half. A mouse-only resize is the defect the split
            # arrows shipped with for one commit.
            kb = script(base, sid, PRESS_KEY,
                        [f'.slot-divider[data-boundary="{d0["key"]}"]', "ArrowRight"])
            print("   key:", json.dumps(kb))
            # ⚠ WAIT, do not read straight back. A handler asks for a frame
            # (`rp()` → `requestAnimationFrame`); it has not painted when the
            # `execute/sync` returns. Reading immediately made this the only
            # flaky check in the file — it passed on one run and reported
            # `440 -> 440` on the next, which read as a product defect and was
            # the probe racing the renderer. Found while falsifying something
            # else, which is the argument for falsifying at all.
            st21 = settle(
                base, sid, PROBE,
                lambda v: any(d["key"] == d0["key"] and d["cx"] > moved["cx"]
                              for d in v.get("dividers", [])))
            after_kb = next((d for d in st21["dividers"] if d["key"] == d0["key"]), None)
            ck("⭐ a handle takes focus and ArrowRight steps it — not mouse-only",
               isinstance(kb, dict) and kb.get("focused") and after_kb
               and after_kb["cx"] > moved["cx"],
               f"{json.dumps(kb)} {moved['cx']} -> "
               f"{after_kb['cx'] if after_kb else None}")

        # --- ⭐⭐ A NARROW TILE CONTAINS ITS OWN CONTROLS ---------------------
        # The operator's report, and the worst defect of the layout as shipped:
        # *"if you make a window too small, the new-slot button, the maximize and
        # the close all flip off the thing into the next window — they escape
        # their bounding box, the window bar overflows into the window to its
        # right."*
        #
        # ⚠ **Hit-testing, not rectangles, and the distinction is the whole
        # check.** `getBoundingClientRect` reports a clipped element's FULL box,
        # so a rect comparison cannot tell *contained by `overflow: hidden`* from
        # *painted over the neighbour* — it reads identically in both. What a
        # person sees is what is painted at a point, so that is what is asked.
        print("\n=== a tile squeezed to a sliver keeps its buttons to itself")
        # Even columns first, so the drag's starting geometry is this phase's
        # own and not the previous phase's residue (see `cycle_to`).
        stn = cycle_to("columns")
        vert = [d for d in stn["dividers"] if d["axis"] == "x"]
        if vert:
            v0 = sorted(vert, key=lambda d: d["cx"])[0]
            # Hard left: the 5% clamp (`parcel::MIN_SHARE`) is what stops it.
            actions_drag(base, sid, v0["cx"], v0["cy"], stn["area"]["x"] + 8, v0["cy"])
            st_n = settle(base, sid, PROBE,
                          lambda v: any(d["key"] == v0["key"] and d["cx"] < v0["cx"] - 40
                                        for d in v.get("dividers", [])))
            boxes = sorted([x for x in st_n["sections"] if x["visible"]],
                           key=lambda s: s["x"])
            narrow = boxes[0] if boxes else None
            right = boxes[1] if len(boxes) > 1 else None
            ck("the drag really did squeeze the first tile",
               narrow is not None and narrow["w"] < 200,
               json.dumps([(b["id"], b["x"], b["w"]) for b in boxes]))
            if narrow and right:
                # Three points just inside the NEIGHBOUR's left edge, down its
                # header band and into its body. None of them may be painted by
                # the sliver's header.
                ys = [right["y"] + 8, right["y"] + 14, right["y"] + 40]
                hits = [script(base, sid, HIT, [right["x"] + 4, y]) for y in ys]
                ck("⭐⭐ nothing from the squeezed window is painted in the window to its right",
                   all(isinstance(h, dict) and h.get("owner") != narrow["id"] for h in hits),
                   f"narrow={narrow['id']} w={narrow['w']} hits={json.dumps(hits)}")
                # …and its own buttons are still reachable where they are.
                own = script(base, sid, HIT,
                             [narrow["x"] + narrow["w"] - 6, narrow["y"] + 14])
                ck("the squeezed window's own header is still its own at its own edge",
                   isinstance(own, dict) and own.get("owner") == narrow["id"],
                   json.dumps(own))
            # A WIDE tile must contain the cluster by LAYOUT, not by clipping —
            # the title ellipsizes and the buttons keep their place.
            wide = [c for c in st_n["ctls"] if c["win"]["visible"] and c["win"]["w"] > 260]
            ck("⭐ at a normal tile width the control cluster is inside the tile by layout",
               wide and all(c["inside"] for c in wide),
               json.dumps([(c["id"], c["win"]["w"], c["box"], c["inside"]) for c in wide]))

        # ⭐⭐ THE ARRANGEMENT BUTTON IS THE WAY OUT, and it has one meaning.
        # It used to be two controls in one position — the arrangement's name
        # while a hidden bit was false, `Reset layout` once it flipped — which is
        # the invisible mode the operator could not manage (B-40). Now pressing
        # it APPLIES the next arrangement to the desk in view, whatever has been
        # done to it, which is both the cycler and the way out of a layout you
        # are lost in.
        print("\n=== the arrangement button re-arranges a desk you have edited")
        st17b = script(base, sid, PROBE)
        print("   ", script(base, sid, CLICK, [".tb-tile"]))
        st18 = wait_for(base, sid, PROBE,
                        lambda v: (v.get("tbTile") or {}).get("preset")
                        != (st17b.get("tbTile") or {}).get("preset"),
                        "the arrangement to change")
        ck("⭐⭐ it re-arranges the desk — nothing parked, no empty slot, every window on screen",
           len(st18["slots"]) == 0
           and not any(w["parked"] for w in st18["tbWins"])
           and all(x["visible"] for x in st18["sections"]),
           json.dumps({"slots": st18["slots"], "tb": st18["tbWins"],
                       "secs": [(x["id"], x["visible"]) for x in st18["sections"]]}))
        ck("it closed nothing — every window is still open",
           len(st18["sections"]) == before_n + 2,
           json.dumps([x["id"] for x in st18["sections"]]))
        ck("⭐ an arranged desk offers handles — a resize needs no authoring first",
           len(st18["dividers"]) >= 1 and all(d["onTop"] for d in st18["dividers"]),
           json.dumps([(d["key"], d["hits"]) for d in st18["dividers"]]))
        ck("it left no drag armed and no shield up",
           st18["dragShield"] and not st18["dragShield"]["on"],
           json.dumps(st18["dragShield"]))

        # ⭐⭐⭐ **B-40 ITSELF, as a measurement.** The operator's sentence was
        # *"I can't figure out when it adds a new window versus when it
        # splits"*, and the mechanism was a generator that re-laid EVERY tile
        # whenever a window opened. The fix was deleting it, so the claim is the
        # one that was false before: **opening a window moves nothing that was
        # not involved.** Nothing else in this file can see that.
        print("\n=== opening a window divides ONE tile and moves no other")
        st_b0 = script(base, sid, PROBE)
        geo0 = {x["id"]: (x["x"], x["y"], x["w"], x["h"])
                for x in st_b0["sections"] if x["visible"]}
        n0 = len(st_b0["sections"])
        print("   ", script(base, sid, SPAWN, ["query"]))
        st_b1 = wait_for(base, sid, PROBE,
                         lambda v: len(v.get("sections", [])) > n0,
                         "one more window")
        geo1 = {x["id"]: (x["x"], x["y"], x["w"], x["h"])
                for x in st_b1["sections"] if x["visible"]}
        moved = [i for i in geo0 if i in geo1 and geo0[i] != geo1[i]]
        ck("⭐⭐⭐ B-40: opening a window moved at most ONE existing tile, not all of them",
           len(moved) <= 1,
           f"moved={moved} of {sorted(geo0)}  before={json.dumps(geo0)} after={json.dumps(geo1)}")
        ck("…and the window that opened is on screen",
           any(x["visible"] and x["id"] not in geo0 for x in st_b1["sections"])
           or not any(w["parked"] and w["id"] not in geo0 for w in st_b1["tbWins"]),
           json.dumps([(x["id"], x["visible"]) for x in st_b1["sections"]]))

        geometry_checks("after re-arranging", st18, "x")

        # --- ⭐⭐⭐ DESKS (§5.5): overflow goes somewhere instead of waiting ---
        # The operator's own model: *"desks would fill, otherwise new windows go
        # to new desks, and new desks are one-to-one with windows."* Same slots,
        # same bar; the one thing that differs is what happens when there is no
        # room — `Overflow::Park` becomes `Overflow::Desk`.
        #
        # ⚠ Every count here is RELATIVE. The suite arrives with whatever the
        # phases above left open, and a fixed number would be a gate that
        # depends on how many windows ran before it (this file has already paid
        # for that twice today).
        print("\n=== desks: a window with nowhere to go gets a desk of its own")
        print("   ", script(base, sid, SET_MODE, ["desks"]))
        st_d0 = wait_for(base, sid, PROBE, lambda v: v.get("overflow") == "desk",
                         "the root to carry data-overflow=desk")
        ck("⭐ the third axis is written, and the layout is still the slot layout",
           st_d0["layout"] == "parcel" and st_d0["bar"] == "task"
           and st_d0["overflow"] == "desk",
           f"{st_d0['layout']}/{st_d0['bar']}/{st_d0['overflow']}")
        ck("⭐⭐ the bar grows a desk strip, with exactly one desk current and a way to add one",
           st_d0["desks"] and sum(1 for d in st_d0["desks"] if d["current"]) == 1
           and all(d["box"]["visible"] for d in st_d0["desks"])
           and st_d0["deskAdd"] and st_d0["deskAdd"]["visible"],
           json.dumps({"desks": st_d0["desks"], "add": st_d0["deskAdd"]}))
        ck("the desk strip is inside the bar, past the window list",
           st_d0["desks"][0]["box"]["x"] > st_d0["start"]["x"]
           and st_d0["desks"][0]["box"]["y"] >= st_d0["taskbar"]["y"] - 1,
           json.dumps(st_d0["desks"][0]["box"]))
        # ⚠ Switching modes must NOT re-lay anything (A4 — "it goes back to
        # that"): the windows kept the slots they were already in.
        ck("switching into desks kept the slots the windows were already in",
           not st_d0["slots"]
           and all(x["slot"] is not None for x in st_d0["sections"] if x["visible"]),
           json.dumps([(x["id"], x["visible"], x["slot"]) for x in st_d0["sections"]]))
        # ⭐⭐ …and a window that arrived PARKED does not stay parked, because
        # this mode's promise is that there is always somewhere to put one. It
        # gets a desk, and the view does NOT follow, since nobody asked to move.
        # Found in a browser: the bar said a window was "waiting" in a mode
        # where nothing waits.
        st_d0b = settle(base, sid, PROBE,
                        lambda v: all(w["desk"] for w in v["tbWins"] if w["parked"]))
        ck("⭐⭐ every off-screen window is ON A DESK — nothing waits where desks exist",
           all(w["desk"] for w in st_d0b["tbWins"] if w["parked"]),
           json.dumps(st_d0b["tbWins"]))

        n_desks = len(st_d0b["desks"])
        n_sections = len(st_d0b["sections"])
        visible_before = {x["id"] for x in st_d0b["sections"] if x["visible"]}
        print("   ", script(base, sid, SPAWN, ["theme"]))
        st_d1 = wait_for(base, sid, PROBE,
                         lambda v: len(v.get("sections", [])) > n_sections,
                         "the overflowing window to open")
        st_d1 = settle(base, sid, PROBE, lambda v: len(v["desks"]) > n_desks)
        ck("⭐⭐⭐ a window with no room made a NEW DESK, and the view followed it",
           len(st_d1["desks"]) == n_desks + 1 and st_d1["desks"][-1]["current"]
           and len([x for x in st_d1["sections"] if x["visible"]]) == 1,
           json.dumps({"desks": st_d1["desks"],
                       "visible": [x["id"] for x in st_d1["sections"] if x["visible"]]}))
        ck("…and nothing was closed — the other windows are held, not gone",
           len(st_d1["sections"]) == n_sections + 1,
           json.dumps([(x["id"], x["cls"]) for x in st_d1["sections"]]))
        ck("⭐ the bar says WHICH desk each off-screen window is on, not that it is waiting",
           all(w["desk"] for w in st_d1["tbWins"] if w["parked"])
           and all(w["parked"] for w in st_d1["tbWins"] if w["id"] in visible_before),
           json.dumps(st_d1["tbWins"]))
        ck("the new desk is one slot, filled — no empty slot card, no welcome",
           st_d1["slots"] == [] and st_d1["emptyState"] is None,
           json.dumps({"slots": st_d1["slots"], "empty": st_d1["emptyState"]}))
        newest = max((x["id"] for x in st_d1["sections"]), key=int)

        # ⭐ D8 — macOS's setting, on by default: clicking a window that lives
        # somewhere else TAKES YOU THERE. The alternative is focusing something
        # invisible, which is this repo's own held-but-not-drawn defect.
        print("\n=== desks: clicking a window on another desk goes there (D8)")
        away = sorted(visible_before, key=int)[0]
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{away}']"]))
        # ⚠ `settle`, earned the same way the split's claim was: with `reveal`
        # deleted, the click does nothing at all — the window stays invisible,
        # which IS the defect — and `wait_for` turned that into an abort with 20
        # checks skipped instead of a named failure.
        st_d2 = settle(base, sid, PROBE,
                       lambda v: any(x["id"] == away and x["visible"]
                                     for x in v.get("sections", [])),
                       tries=16)
        ck("⭐⭐ D8: the view switched to the desk that window was on",
           not st_d2["desks"][-1]["current"]
           and sum(1 for d in st_d2["desks"] if d["current"]) == 1,
           json.dumps(st_d2["desks"]))
        ck("…and the window is on screen there, in a slot",
           any(x["id"] == away and x["visible"] and x["slot"] is not None
               for x in st_d2["sections"]),
           json.dumps([(x["id"], x["visible"], x["slot"]) for x in st_d2["sections"]]))

        # ⭐⭐ §4.4's churn, GNOME's rule: the desk overflow MADE is disposable.
        print("\n=== desks: a desk overflow made is disposable, one you made is not")
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{newest}']"]))
        st_d2a = wait_for(base, sid, PROBE,
                          lambda v: any(x["id"] == newest and x["visible"]
                                        for x in v.get("sections", [])),
                          "back to the overflow desk")
        here = next(d["id"] for d in st_d2a["desks"] if d["current"])
        print("   ", script(base, sid, CLICK,
                            [f'.window[data-instance="{newest}"] header .close']))
        # ⚠ **Still there**, and deliberately: a desk is never swept from under
        # you. Overflowing to a new desk and then closing that window would
        # otherwise teleport you somewhere else while you stood on it.
        st_d2b = settle(base, sid, PROBE,
                        lambda v: not any(x["id"] == newest
                                          for x in v.get("sections", [])))
        ck("⭐ the desk you are STANDING ON is not swept out from under you",
           len(st_d2b["desks"]) == n_desks + 1
           and any(d["current"] and d["vacant"] for d in st_d2b["desks"]),
           json.dumps(st_d2b["desks"]))
        other = next(d["id"] for d in st_d2b["desks"] if d["id"] != here)
        print("   ", script(base, sid, CLICK, [f'.tb-desk[data-desk-id="{other}"]']))
        st_d3 = wait_for(base, sid, PROBE,
                         lambda v: len(v.get("desks", [])) == n_desks,
                         "the disposable desk to be swept once left")
        ck("⭐⭐ and once you leave, the desk overflow made is swept",
           len(st_d3["desks"]) == n_desks
           and all(d["id"] != here for d in st_d3["desks"]),
           json.dumps(st_d3["desks"]))
        ck("…leaving you on a real desk with your windows on screen",
           any(x["visible"] for x in st_d3["sections"]),
           json.dumps([(x["id"], x["visible"]) for x in st_d3["sections"]]))

        # ⭐⭐ `+` AND THE CROSS-DESK MOVE — which is the only way a window
        # changes desks, and without it `+` makes a desk you cannot put
        # anything on, because every taskbar click takes you TO the window (D8).
        print("\n=== desks: + makes a desk, and a window can be brought to it")
        print("   ", script(base, sid, CLICK, [".tb-desk-add"]))
        st_d4 = wait_for(base, sid, PROBE,
                         lambda v: len(v.get("desks", [])) == n_desks + 1,
                         "the + button to add a desk")
        ck("⭐ `+` adds a desk, switches to it, and it is EMPTY — a place with nothing on it",
           st_d4["desks"][-1]["current"] and st_d4["desks"][-1]["vacant"]
           and not any(x["visible"] for x in st_d4["sections"]),
           json.dumps({"desks": st_d4["desks"],
                       "visible": [x["id"] for x in st_d4["sections"] if x["visible"]]}))
        ck("an empty desk you made shows the backdrop, not a slot card",
           st_d4["emptyState"] is not None and st_d4["slots"] == [],
           json.dumps({"empty": st_d4["emptyState"], "slots": st_d4["slots"]}))
        mine = st_d4["desks"][-1]["id"]
        # ⭐⭐ Bring a window here. The empty slot on screen IS the affordance:
        # *"a window you click fills the empty place you are looking at"* — the
        # same rule a newly-opened window follows.
        guest = next(w["id"] for w in st_d4["tbWins"] if w["parked"])
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{guest}']"]))
        st_d4b = settle(base, sid, PROBE,
                        lambda v: any(x["id"] == guest and x["visible"]
                                      for x in v.get("sections", [])),
                        tries=16)
        ck("⭐⭐⭐ a window from another desk can be BROUGHT to the desk you are on",
           any(x["id"] == guest and x["visible"] and x["slot"] is not None
               for x in st_d4b["sections"])
           and any(d["id"] == mine and d["current"] for d in st_d4b["desks"]),
           json.dumps({"desks": st_d4b["desks"],
                       "visible": [(x["id"], x["slot"])
                                   for x in st_d4b["sections"] if x["visible"]]}))
        # ⚠ …and it SURVIVES the frames after it. A move that only puts the
        # window in the new slot leaves it in TWO, and the next sync's dedup
        # keeps the first — the desk it came from — so the move undoes itself
        # one frame later.
        import time as _tt2
        _tt2.sleep(1.0)
        st_d4c = script(base, sid, PROBE)
        ck("⭐⭐ …and the move survives the frames after it — it does not undo itself",
           any(x["id"] == guest and x["visible"] for x in st_d4c["sections"]),
           json.dumps([(x["id"], x["visible"], x["slot"]) for x in st_d4c["sections"]]))

        # ⚠ **A desk with nothing to keep is swept when you leave it, whoever
        # made it** — §4.4's rule stated once rather than twice, and the reason
        # is that nothing on the surface REMOVES a desk: a desk pinned by `+`
        # and left empty would be stranded in the bar with no way out. What
        # carries *"a desk persists empty"* is having SHAPED it.
        print("\n=== desks: a desk persists once there is something to persist")
        rv = script(base, sid, REVEAL_ARROWS,
                    [f'.window[data-instance="{guest}"] .split-strip'])
        print("   reveal:", json.dumps(rv))
        print("   ", script(base, sid, CLICK,
                            [f'.window[data-instance="{guest}"] .split-arrow[data-dir="down"]']))
        settle(base, sid, PROBE, lambda v: len(v.get("slots", [])) == 1, tries=16)
        # Send the guest back where it came from, leaving a shaped, empty desk.
        print("   ", script(base, sid, CLICK, [f".tb-win[data-instance='{guest}']"]))
        settle(base, sid, PROBE,
               lambda v: not any(d["id"] == mine and d["current"] for d in v["desks"]),
               tries=12)
        st_d5 = settle(base, sid, PROBE,
                       lambda v: any(d["id"] == mine and not d["current"] and d["vacant"]
                                     for d in v["desks"]), tries=12)
        ck("⭐⭐ a desk you PARCELLED survives being left empty — a shape is something to keep",
           any(d["id"] == mine for d in st_d5["desks"]), json.dumps(st_d5["desks"]))

        # --- ⭐⭐⭐ DESKS → TILED: NOTHING IS LEFT ON A DESK WITH NO BUTTON ---
        # The operator's report, and the worst of the placement defects:
        # *"I switched from scrolling to the fixed tile window — it came up with
        # one window in and then all the three empty slots. I have to click the
        # windows to populate the slots."*
        #
        # *Tiled* and *Desks* differ in one axis (`data-overflow`), and the desk
        # STRIP exists under only one value of it. So every desk the desks mode
        # made kept its windows after the switch — `display: none`, on a desk
        # with no button, reachable only by guessing that a taskbar click would
        # fetch them. The fix folds every other desk onto the one surface the
        # mode has (`Desks::fold_onto_the_desk_in_view`), so a window is either
        # in a slot or on the bench, and the bench is in the bar.
        #
        # ⚠ The premise is BUILT here rather than inherited: the phases above
        # leave their windows on the home desk, and a fold with nothing to fold
        # is a check that cannot fail.
        print("\n=== desks → tiled: no window is stranded on a desk with no button")
        print("   ", script(base, sid, CLICK, [".tb-desk-add"]))
        st_f0 = wait_for(base, sid, PROBE, lambda v: v["desks"] and v["desks"][-1]["current"],
                         "a new desk to stand on")
        print("   ", script(base, sid, SPAWN, ["shell"]))
        st_f1 = wait_for(base, sid, PROBE,
                         lambda v: len(v.get("sections", [])) > len(st_f0["sections"]),
                         "a window on the new desk")
        on_desks = len([d for d in st_f1["desks"] if d["box"]["visible"] and not d["vacant"]])
        ck("premise: two or more desks have windows on them before the switch",
           on_desks >= 2, json.dumps(st_f1["desks"]))

        print("   ", script(base, sid, SET_MODE, ["tiled"]))
        st_f2 = wait_for(base, sid, PROBE, lambda v: v.get("overflow") == "park",
                         "the bench layout")
        # ⚠⚠ **`data-desk` on a taskbar button is the tell.** It is written only
        # for a window that is on ANOTHER desk — a window on the bench has no
        # desk at all — so one surviving the switch is precisely a window the
        # person cannot reach: the bar says *on desk 3* and there is no 3.
        ck("⭐⭐⭐ after the switch, no window is on another desk",
           all(w["desk"] is None for w in st_f2["tbWins"]),
           json.dumps([(w["title"], w["desk"], w["parked"]) for w in st_f2["tbWins"]]))
        ck("⭐ every window is either in a slot on screen or named on the bench",
           len([s for s in st_f2["sections"] if s["visible"]])
           + len([w for w in st_f2["tbWins"] if w["parked"]]) == len(st_f2["tbWins"]),
           json.dumps({"visible": [s["id"] for s in st_f2["sections"] if s["visible"]],
                       "parked": [w["id"] for w in st_f2["tbWins"] if w["parked"]]}))
        # ⭐⭐ And the other half of the report: no EMPTY SLOT sits there while a
        # window waits on the bench. That pairing — a hole on screen and a
        # window with nowhere to be — is the thing he had to fix by hand, one
        # taskbar click at a time.
        ck("⭐⭐ no empty slot is left while a window waits on the bench",
           not (st_f2["slots"] and any(w["parked"] for w in st_f2["tbWins"])),
           json.dumps({"slots": [s["slot"] for s in st_f2["slots"]],
                       "parked": [w["id"] for w in st_f2["tbWins"] if w["parked"]]}))
        # Put the mode back for the cleanup below, which needs the desk strip.
        print("   ", script(base, sid, SET_MODE, ["desks"]))
        st_d4 = wait_for(base, sid, PROBE, lambda v: v.get("overflow") == "desk" and v["desks"],
                         "the desks mode back")
        # ⭐⭐⭐ **THE OPERATOR'S REPORT, measured on the screen.**
        #
        #   *"I switched from something to desk mode. It has me on desk 2.
        #   Desk 1 is empty. It took all the windows and put everything into
        #   desk 2."*
        #
        # The phase above left the view on the desk the last overflow made, and
        # the fold used to consolidate every window onto THAT desk — leaving the
        # home desk empty and the view parked on an un-named one, which is what
        # came back when desks were re-enabled. A mode with no desk strip now
        # stands on desk 1, so this round trip is reversible.
        ck("⭐⭐⭐ a round trip through a bench mode comes back on DESK 1",
           st_d4["desks"][0]["current"], json.dumps(st_d4["desks"]))
        ck("…and desk 1 is the one holding windows, not the empty one",
           not st_d4["desks"][0]["vacant"], json.dumps(st_d4["desks"]))

        # Back to the one-desk slot layout for the phases below. ⚠ The click
        # onto the home desk that used to be here is gone — the two checks above
        # are the claim that it is unnecessary, and leaving it would have made
        # them untestable. (It was there because leaving the suite standing on
        # the desk this phase SHAPED hands the backdrop phase below a desk that
        # keeps its own two slots, by design, and its failure would read as the
        # backdrop being broken.)
        print("   ", script(base, sid, SET_MODE, ["tiled"]))
        wait_for(base, sid, PROBE, lambda v: v.get("overflow") == "park",
                 "back to the one-desk slot layout")

        # --- ⭐⭐ AN UNDIVIDED DESK IS THE BACKDROP, NOT A SLOT ---------------
        # The operator, on the tiled layout with nothing in it: *"somehow it's
        # treating the whole window as a slot … you can't close the base slot,
        # so this is just a bug but it thinks it's a slot. And then I open File
        # Manager and now it's treating it like a full-size window."*
        #
        # Both halves are one rendering mistake: a desk of ONE empty slot is the
        # whole surface with nothing in it — the backdrop — and drawing it as a
        # dashed slot card announced *slot mode is active* on a surface nobody
        # had parcelled, with a `×` that `Desk::remove_slot` refuses by design.
        print("\n=== closing the last window leaves the backdrop, not a dead slot")
        import time as _tt
        for _ in range(12):
            stc = script(base, sid, PROBE)
            live = [x for x in stc["sections"] if x["id"]]
            if not live:
                break
            script(base, sid, CLICK,
                   [f'.window[data-instance="{live[0]["id"]}"] header .close'])
            _tt.sleep(0.4)
        st_bd = wait_for(base, sid, PROBE, lambda v: not v.get("sections"),
                         "every window to close")
        ck("⭐⭐ an empty tiled desk shows the WELCOME, not an 'Empty slot' card",
           st_bd["emptyState"] is not None and st_bd["emptyState"]["box"]["visible"]
           and st_bd["emptyState"]["variant"] == "none-open" and st_bd["slots"] == [],
           json.dumps({"empty": st_bd["emptyState"], "slots": st_bd["slots"]}))
        # ⚠ Across the whole surface, because *"no slot card"* already implies
        # *"no remove button on a slot card"* — asked per-slot this would be
        # vacuously true and could not fail. `Desk::remove_slot` refuses the
        # last slot, so a `×` in this state is a control that does nothing.
        ck("⭐⭐ and no `×` exists anywhere on it — the control that could never work",
           st_bd["removeBtns"] == 0, f"slot-remove buttons = {st_bd['removeBtns']}")
        ck("an undivided desk has no boundary to drag either",
           st_bd["dividers"] == [], json.dumps(st_bd["dividers"]))
        # The way back: the taskbar is still there, so the menu still opens.
        print("   ", script(base, sid, CLICK, [".tb-start"]))
        wait_for(base, sid, PROBE, lambda v: v.get("menuOpen") is True,
                 "the start menu on an empty desk")
        print("   ", script(base, sid, SPAWN, ["settings"]))
        st_bk = wait_for(base, sid, PROBE, lambda v: len(v.get("sections", [])) == 1,
                         "a window to open on the empty desk")
        ck("⭐ opening a window on an empty desk fills the surface and clears the hint",
           st_bk["emptyState"] is None
           and abs(st_bk["sections"][0]["w"] - st_bk["area"]["w"]) <= 8,
           json.dumps({"empty": st_bk["emptyState"],
                       "win": (st_bk["sections"][0]["w"], st_bk["area"]["w"])}))

        # --- back to stack --------------------------------------------------
        print("\n=== switching back leaves no residue")
        script(base, sid, SET_MODE, ["stack"])
        st6 = wait_for(base, sid, PROBE, lambda v: v.get("layout") == "scroll",
                       "the root to go back to data-layout=scroll")
        ck("the bar axis went back to the sidebar", st6["bar"] == "side", st6["bar"])
        ck("the palette is a sidebar again", st6["palette"]["visible"]
           and st6["flexDirection"] == "row", json.dumps(st6["palette"]))
        ck("the taskbar is hidden again", not st6["taskbar"]["visible"])
        ck("the card inset comes back", st6["host"]["x"] == 4, f"host.x={st6['host']['x']}")
        ck("the maximize button comes back",
           st6["surfaceBtn"] and st6["surfaceBtn"]["glyph"] != "\u2581",
           json.dumps(st6["surfaceBtn"]))
        ck("the resize grip comes back",
           st6["grip"] is not None and st6["grip"]["visible"], json.dumps(st6["grip"]))
        ck("no window is left hidden", all(s["visible"] for s in st6["sections"]),
           json.dumps(st6["sections"]))
        # ⭐ The tiled arrangement wrote four inline properties on every
        # section. If leaving it does not remove them, the window stays pinned
        # where its tile was while the flex column lays out around it — a
        # window floating over the scrolling list.
        ck("⭐ no inline tile geometry survives the switch back", all(
            not s["inline"]["position"] and not s["inline"]["left"]
            and not s["inline"]["top"] and not s["inline"]["width"]
            for s in st6["sections"]),
           json.dumps([(s["id"], s["inline"]) for s in st6["sections"]]))
        ck("the sections are a column again (same x, descending y)", (lambda t: all(
            abs(a["x"] - b["x"]) <= 1 for a, b in zip(t, t[1:])))(
                sorted([s for s in st6["sections"] if s["visible"]], key=lambda s: s["y"])),
           json.dumps([(s["id"], s["x"], s["y"]) for s in st6["sections"]]))
        ck("the taskbar's arrangement button is gone with the mode",
           st6["tbTile"] is None or not st6["tbTile"]["box"]["visible"],
           json.dumps(st6["tbTile"]))
        # ⭐ The empty-slot placeholders are absolutely positioned elements the
        # parcel layout appended to the window area. If leaving the layout does
        # not remove them, they float over the scrolling column as dashed
        # rectangles nobody can explain.
        ck("⭐ no empty-slot placeholder survives the switch back",
           st6["slots"] == [], json.dumps(st6["slots"]))
        # Same hazard, same shape: a handle is an absolutely-positioned child of
        # the window area, and one left behind is a 10 px accent-coloured bar
        # floating over a scrolling column, resizing a layout nobody is in.
        ck("⭐ no resize handle survives the switch back",
           st6["dividers"] == [], json.dumps(st6["dividers"]))
        ck("no section is left claiming a slot",
           all(x["slot"] is None and not x["slotFocus"] for x in st6["sections"]),
           json.dumps([(x["id"], x["slot"]) for x in st6["sections"]]))

        # --- ⭐⭐ WHERE A NEW WINDOW APPEARS, AND THE FIVE SURFACES AGREEING --
        # `REFERENCE-WINDOW-PLACEMENT.md`'s G2, and the operator's own reading
        # of it: *"we have the open windows stack, which shows it … but the
        # location and the view is actually not matching. Right now our setting
        # is to put new windows at the top of the stack. So maybe we want to
        # align those two."*
        #
        # ⚠ Native tests gate the permutation (`window_order::present`) and
        # cannot reach either half of what is actually claimed here: that the
        # COLUMN reverses, and that it reverses **without reparenting a
        # section**. The second is the one that matters — moving a `<section>`
        # in the DOM to re-sequence the column would reload the `<iframe>`
        # inside it, which is an app losing its state because somebody changed a
        # list order. So the mechanism is a flex reversal, and this is the only
        # instrument that can tell a reversal from a reorder.
        print("\n=== where a new window appears: one order, five surfaces")
        print("   ", script(base, sid, SPAWN, ["theme"]))
        st_o0 = wait_for(base, sid, PROBE, lambda v: len(v.get("sections", [])) >= 2,
                         "a second window in the column")
        ck("premise: at least two windows are open in the scrolling column",
           len([s for s in st_o0["sections"] if s["visible"]]) >= 2,
           json.dumps([(s["id"], s["y"]) for s in st_o0["sections"]]))
        ck("⭐ the default is `first`, and it needs no flex reversal — the DOM "
           "is already newest-first",
           st_o0["newOrder"] == "first" and "reverse" not in (st_o0["areaFlex"] or ""),
           f"neworder={st_o0['newOrder']} flex={st_o0['areaFlex']}")
        # The newest window is the one with the highest instance id in this
        # suite (nothing here reloads, so no window has been handed a claimed
        # id), and with `first` it is the topmost box on screen.
        newest_id = max((s["id"] for s in st_o0["sections"] if s["visible"]), key=int)
        top_first = min((s for s in st_o0["sections"] if s["visible"]),
                        key=lambda s: s["y"])["id"]
        ck("⭐ with `first`, the newest window is at the TOP of the column",
           top_first == newest_id, f"top={top_first} newest={newest_id}")
        ck("⭐⭐ …and the Open Windows list already agrees with it",
           [e["id"] for e in st_o0["openList"]] == [s["id"] for s in sorted(
               [s for s in st_o0["sections"] if s["visible"]], key=lambda s: s["y"])],
           json.dumps({"list": [e["id"] for e in st_o0["openList"]],
                       "column": [(s["id"], s["y"]) for s in st_o0["sections"]]}))
        # The DOM order, recorded now, so the claim below is about the same
        # elements and not about a set that happened to match.
        dom_before = [s["id"] for s in st_o0["sections"]]

        print("   ", script(base, sid, SET_NEW_ORDER, ["last"]))
        st_o1 = wait_for(base, sid, PROBE, lambda v: v.get("newOrder") == "last",
                         "the window area to carry data-neworder=last")
        ck("⭐⭐ with `last`, the newest window is at the BOTTOM of the column",
           max((s for s in st_o1["sections"] if s["visible"]),
               key=lambda s: s["y"])["id"] == newest_id,
           json.dumps([(s["id"], s["y"]) for s in st_o1["sections"]]))
        ck("⭐ the stylesheet did it with a flex reversal",
           st_o1["areaFlex"] == "column-reverse", str(st_o1["areaFlex"]))
        # ⭐⭐⭐ THE ONE THAT MATTERS. Same elements, same DOM order: nothing was
        # moved, so nothing was reparented, so no iframe reloaded.
        ck("⭐⭐⭐ NOT ONE SECTION MOVED IN THE DOM — a reversal, not a reorder",
           [s["id"] for s in st_o1["sections"]] == dom_before,
           f"before={dom_before} after={[s['id'] for s in st_o1['sections']]}")
        # …and the palette's list followed, which is the half the operator
        # actually complained about. ⚠ Compared as a SEQUENCE of window ids
        # against the boxes on screen, top to bottom — a length check would be
        # vacuously true whatever the order, which is exactly the defect.
        column_ids = [s["id"] for s in sorted(
            [s for s in st_o1["sections"] if s["visible"]], key=lambda s: s["y"])]
        ck("⭐⭐ the Open Windows list reads top-to-bottom in the column's order",
           [e["id"] for e in st_o1["openList"]] == column_ids,
           json.dumps({"list": [e["id"] for e in st_o1["openList"]],
                       "column": column_ids}))

        # The taskbar is the fourth surface, and it only exists in a bar mode.
        print("   ", script(base, sid, SET_MODE, ["desktop"]))
        st_o2 = wait_for(base, sid, PROBE, lambda v: v.get("bar") == "task" and v["tbWins"],
                         "the taskbar")
        ck("⭐⭐ with `last`, the newest window is the LAST taskbar button",
           st_o2["tbWins"] and st_o2["tbWins"][-1]["id"] == newest_id,
           json.dumps([(w["id"], w["title"]) for w in st_o2["tbWins"]]))
        print("   ", script(base, sid, SET_NEW_ORDER, ["first"]))
        st_o3 = settle(base, sid, PROBE,
                       lambda v: v["tbWins"] and v["tbWins"][0]["id"] == newest_id)
        ck("⭐⭐ …and with `first` it is the FIRST one — the bar follows the "
           "same preference the column does",
           st_o3["tbWins"] and st_o3["tbWins"][0]["id"] == newest_id,
           json.dumps([(w["id"], w["title"]) for w in st_o3["tbWins"]]))
        ck("the preference is written on the window area in every mode, not "
           "just the scrolling ones",
           st_o3["newOrder"] == "first", str(st_o3["newOrder"]))
    finally:
        try:
            wd("DELETE", f"{base}/session/{sid}")
        except Exception:
            pass

    print(f"\n>>> {len(checks) - len(fails)}/{len(checks)} checks passed")
    if fails:
        print(">>> FAILED: " + ", ".join(fails))
        return 1
    print(">>> desktop mode behaves as designed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
