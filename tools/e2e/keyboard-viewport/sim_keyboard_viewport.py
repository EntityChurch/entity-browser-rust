"""Simulate a phone's keyboard / resume signals against keyboard_viewport (B-276).

No rig opens a real on-screen keyboard, so this fakes what a phone tells the
page — visualViewport.height/scale, (pointer: coarse), document.hidden — in a
real Firefox, and checks that --vvh / kb-open never outlive the keyboard, the
chrome cannot be left scrolled, and a field is revealed only when hidden.

    make e2e-grid GRID_PORT=4491          # a private node
    make wasm && make serve PORT=8493     # in another shell
    python3 tools/e2e/keyboard-viewport/sim_keyboard_viewport.py \
        http://localhost:4491 http://localhost:8493/

Exit 0 = all pass. Measured 2026-12-03: 14/14 with B-276's fix, 10/14 FAIL at
06928d98 (the body left at 408 of 788 px, the menu box left scrolled).
NOT covered: Firefox Android's real event order — the operator's phone is the check.
"""
import sys, time, json
from selenium import webdriver
from selenium.webdriver.firefox.options import Options

GRID = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:4491"
URL = sys.argv[2] if len(sys.argv) > 2 else "http://localhost:8493/"

opts = Options()
drv = webdriver.Remote(command_executor=GRID, options=opts)
drv.set_window_size(412, 900)
fails = []

def js(s, *a):
    return drv.execute_script(s, *a)

def state(label):
    st = js("""
      const r=document.documentElement, h=document.getElementById('dom-layer');
      const wm=h&&h.shadowRoot&&h.shadowRoot.querySelector('.window-manager');
      return {vvh:r.style.getPropertyValue('--vvh'), kb:r.classList.contains('kb-open'),
              hostkb:h&&h.classList.contains('kb-open'),
              body:document.body.getBoundingClientRect().height, inner:innerHeight,
              wmTop:wm?wm.scrollTop:null, bodyTop:document.body.scrollTop,
              rootTop:document.scrollingElement.scrollTop};""")
    print(f"{label:<48} {json.dumps(st)}")
    return st

def check(label, cond):
    print(("  PASS " if cond else "  FAIL ") + label)
    if not cond:
        fails.append(label)

try:
    drv.get(URL)
    for _ in range(120):
        if js("const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.window-area'))"):
            break
        time.sleep(0.5)
    else:
        raise SystemExit("app did not boot")
    time.sleep(2)
    # The fakes. A test field inside the window area (shadow tree) = a shell window's input.
    js("""
      const mm=window.matchMedia.bind(window);
      window.matchMedia=q=>q.includes('pointer: coarse')?{matches:true,media:q,addListener(){},removeListener(){},addEventListener(){},removeEventListener(){}}:mm(q);
      window.__vvh=innerHeight; window.__hidden=false;
      Object.defineProperty(visualViewport,'height',{get:()=>window.__vvh,configurable:true});
      Object.defineProperty(visualViewport,'scale',{get:()=>1,configurable:true});
      Object.defineProperty(document,'hidden',{get:()=>window.__hidden,configurable:true});
      const area=document.getElementById('dom-layer').shadowRoot.querySelector('.window-area');
      const i=document.createElement('input'); i.type='text'; i.id='simfield'; area.prepend(i);
      window.__field=i;
      window.__resize=()=>visualViewport.dispatchEvent(new Event('resize'));
    """)
    full = js("return innerHeight")
    kb = full - 380

    js("window.__resize()")
    s = state("A baseline, no keyboard")
    check("A: no --vvh, no kb-open", s["vvh"] == "" and not s["kb"])

    js("window.__resize(); window.__vvh=%d; window.__field.focus(); window.__resize()" % kb)
    s = state("B field focused, keyboard up")
    check("B: kb-open on root and host, --vvh = visible height",
          s["kb"] and s["hostkb"] and s["vvh"] == f"{kb}px")

    js("window.__field.blur()")  # keyboard gone, browser sent NO resize
    time.sleep(0.2)
    s = state("C field blurred, no resize event")
    check("C: closed, --vvh removed, body full height",
          not s["kb"] and s["vvh"] == "" and abs(s["body"] - full) < 2)

    # R: open, phone idles (hidden), returns still REPORTING the keyboard height, then settles silently.
    js("window.__vvh=%d; window.__resize(); window.__field.focus(); window.__vvh=%d; window.__resize()" % (full, kb))
    s = state("R0 keyboard up before idle")
    check("R0: open", s["kb"])
    js("window.__hidden=true; document.dispatchEvent(new Event('visibilitychange'))")
    s = state("R1 hidden")
    check("R1: closed while hidden", not s["kb"] and s["vvh"] == "")
    js("window.__hidden=false; document.dispatchEvent(new Event('visibilitychange'))")
    s = state("R2 visible, stale keyboard-sized report")
    check("R2: not open on a stale report", not s["kb"] and abs(s["body"] - full) < 2)
    js("window.__vvh=%d" % full)  # settles, no event
    time.sleep(1.8)
    s = state("R3 settled silently, after re-reads")
    check("R3: full height", not s["kb"] and abs(s["body"] - full) < 2)

    # E: app switch with no visibilitychange; the keyboard was dismissed while away.
    js("window.__vvh=%d; window.__resize()" % kb)
    s = state("E0 keyboard up (field still focused)")
    check("E0: open", s["kb"])
    js("window.__vvh=%d; window.dispatchEvent(new Event('focus'))" % full)
    s = state("E1 window focus, keyboard gone, no resize")
    check("E1: closed", not s["kb"] and s["vvh"] == "")

    # F: the chrome cannot be left scrolled.
    js("window.__field.blur()")
    time.sleep(0.1)
    js("""const wm=document.getElementById('dom-layer').shadowRoot.querySelector('.window-manager');
          wm.scrollTop=300; document.body.scrollTop=300; document.getElementById('app-container').scrollTop=300;
          document.scrollingElement.scrollTop=300;""")
    time.sleep(0.2)
    s = state("F after scripted scroll of the chrome")
    check("F: window-manager, body, root all at 0",
          s["wmTop"] == 0 and s["bodyTop"] == 0 and s["rootTop"] == 0)

    # F2: the menu taller than the page (a squeezed page with the menu open) — the
    # window-manager overflows, so a `hidden` one CAN be scrolled, menu off the top.
    js("""const sr=document.getElementById('dom-layer').shadowRoot;
          const pal=sr.querySelector('.command-palette'); const d=document.createElement('div');
          d.id='simtall'; d.style.height='2000px'; d.style.flex='none'; pal.appendChild(d);
          sr.querySelector('.window-manager').scrollTop=300;
          sr.querySelector('.window-manager').scrollIntoView;""")
    time.sleep(0.2)
    s = state("F2 menu overflowing, scripted scroll")
    js("const sr=document.getElementById('dom-layer').shadowRoot; sr.getElementById('simtall').remove()")
    check("F2: window-manager stays at 0 (menu reachable)", s["wmTop"] == 0)

    # G: pinch zoom does not freeze the state (a zoomed reading used to be ignored).
    js("window.__field.focus(); window.__vvh=%d; window.__resize()" % kb)
    js("Object.defineProperty(visualViewport,'scale',{get:()=>2,configurable:true}); window.__vvh=%d; window.__resize()" % (full / 2))
    s = state("G zoomed x2, keyboard closed")
    check("G: closed (h*scale = full)", not s["kb"] and s["vvh"] == "")

    # H: reveal. Restore unzoomed first.
    js("Object.defineProperty(visualViewport,'scale',{get:()=>1,configurable:true}); window.__field.blur()")
    time.sleep(0.1)
    js("""const area=document.getElementById('dom-layer').shadowRoot.querySelector('.window-area');
          const sp=document.createElement('div'); sp.id='simspace'; sp.style.cssText='height:1500px;flex:none';
          const f2=document.createElement('input'); f2.type='text'; f2.id='simlow';
          area.appendChild(sp); area.appendChild(f2); area.scrollTop=0; window.__low=f2; window.__area=area;""")
    js("window.__vvh=%d; window.__resize(); window.__field.focus({preventScroll:true}); window.__vvh=%d; window.__resize()" % (full, kb))
    before = js("return window.__area.scrollTop")
    # Headless Firefox delivers no focus events to a window without system focus;
    # a phone's tap does. __focus() focuses and, if no real focusin came, sends one.
    js("""window.__focus=el=>{let got=false; const l=()=>got=true; document.addEventListener('focusin',l,{once:true});
          el.focus({preventScroll:true}); if(!got){document.removeEventListener('focusin',l);
          el.dispatchEvent(new FocusEvent('focusin',{bubbles:true,composed:true})); return 'synthetic';} return 'real';}""")
    print("  focusin delivered:", js("window.__field.blur(); return window.__focus(window.__field)"))  # a rebuild's re-focus
    time.sleep(0.1)
    after = js("return window.__area.scrollTop")
    print(f"H1 visible field re-focused: area.scrollTop {before} -> {after}")
    check("H1: a visible field re-focused does not move the window area", before == after)
    js("window.__focus(window.__low)")
    time.sleep(0.1)
    r = js("const r=window.__low.getBoundingClientRect(); return [r.top, r.bottom, window.__area.scrollTop]")
    print(f"H2 low field focused with keyboard up: top/bottom/areaTop {r}")
    check("H2: a field under the keyboard is brought into the visible height", r[0] >= 0 and r[1] <= kb)

finally:
    drv.quit()

print("\nRESULT:", "ALL PASS" if not fails else f"{len(fails)} FAIL: {fails}")
sys.exit(1 if fails else 0)
