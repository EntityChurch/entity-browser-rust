//! ⭐ **xterm.js, vendored and isolated** (`B-375` T10; ruled 12-13 (n)): the Terminal window's screen.
//!
//! The emulator is xterm.js 6.0.0 with its fit addon, the three files in `vendor/xterm/` (version and
//! digests in `vendor/xterm/VERSION`), embedded here and put on the page the first time a terminal
//! opens. No npm, no fetch, no service-worker path: the bytes are in the wasm.
//!
//! ⛔ **This module is the whole boundary, and it is three things wide:** bytes in ([`Xterm::write`]),
//! what a person typed out (`on_input`, as the bytes a shell expects: xterm encodes the keys, the
//! paste, bracketed paste and application cursor mode), and the size in cells (`on_resize`, and
//! [`Xterm::fit`] to the element). Nothing else of xterm's API leaves this file, so replacing it
//! touches nothing but this file.

use crate::base::theme_tokens::THEME_CHANGE_EVENT;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

const XTERM_JS: &str = include_str!("../../../vendor/xterm/xterm.js");
const FIT_JS: &str = include_str!("../../../vendor/xterm/addon-fit.js");
const XTERM_CSS: &str = include_str!("../../../vendor/xterm/xterm.css");

/// The classes xterm's script defines on the global, as paths from it.
const TERMINAL_CLASS: &[&str] = &["Terminal"]; // i18n-ignore — a JS global's name
const FIT_CLASS: &[&str] = &["FitAddon", "FitAddon"]; // i18n-ignore — a JS global's name

#[wasm_bindgen]
extern "C" {
    /// `Terminal`, made by [`construct`].
    type JsTerminal;
    #[wasm_bindgen(method)]
    fn open(this: &JsTerminal, parent: &web_sys::HtmlElement);
    #[wasm_bindgen(method)]
    fn write(this: &JsTerminal, data: &js_sys::Uint8Array);
    #[wasm_bindgen(method, js_name = onData)]
    fn on_data(this: &JsTerminal, listener: &Closure<dyn FnMut(String)>) -> Disposable;
    #[wasm_bindgen(method, js_name = onBinary)]
    fn on_binary(this: &JsTerminal, listener: &Closure<dyn FnMut(String)>) -> Disposable;
    #[wasm_bindgen(method, js_name = onResize)]
    fn on_resize(this: &JsTerminal, listener: &Closure<dyn FnMut(JsValue)>) -> Disposable;
    #[wasm_bindgen(method, js_name = loadAddon)]
    fn load_addon(this: &JsTerminal, addon: &FitAddon);
    #[wasm_bindgen(method)]
    fn dispose(this: &JsTerminal);
    #[wasm_bindgen(method, getter)]
    fn cols(this: &JsTerminal) -> u16;
    /// xterm's live options: setting `theme` on it repaints the screen in the new colours.
    #[wasm_bindgen(method, getter, js_name = options)]
    fn live_options(this: &JsTerminal) -> JsValue;
    #[wasm_bindgen(method, getter)]
    fn rows(this: &JsTerminal) -> u16;

    type Disposable;
    #[wasm_bindgen(method, js_name = dispose)]
    fn release(this: &Disposable);

    /// `FitAddon.FitAddon`, made by [`construct`].
    type FitAddon;
    #[wasm_bindgen(method)]
    fn fit(this: &FitAddon);
}

/// `new <global>.<path…>(args…)`: the classes xterm's script put on the global.
fn construct(path: &[&str], args: &js_sys::Array) -> Result<JsValue, String> {
    let mut class: JsValue = js_sys::global().into();
    for name in path {
        class = js_sys::Reflect::get(&class, &JsValue::from_str(name)).map_err(|e| format!("{e:?}"))?;
    }
    let class: js_sys::Function = class.dyn_into().map_err(|_| format!("{} is not a class", path.join(".")))?; // i18n-ignore — dev diagnostic
    js_sys::Reflect::construct(&class, args).map_err(|e| format!("{e:?}"))
}

/// Put xterm's script on the page once (it defines `Terminal` and `FitAddon` on the global). An
/// inline script runs as it is inserted, so it is there on return.
fn ensure_loaded() -> Result<(), String> {
    let global = js_sys::global();
    if js_sys::Reflect::has(&global, &JsValue::from_str(TERMINAL_CLASS[0])).unwrap_or(false) {
        return Ok(());
    }
    let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?; // i18n-ignore — dev diagnostic
    let head = doc.head().ok_or("no head")?; // i18n-ignore — dev diagnostic
    for code in [XTERM_JS, FIT_JS] {
        let script = doc.create_element("script").map_err(|e| format!("{e:?}"))?;
        script.set_text_content(Some(code));
        head.append_child(&script).map_err(|e| format!("{e:?}"))?;
    }
    if !js_sys::Reflect::has(&global, &JsValue::from_str(TERMINAL_CLASS[0])).unwrap_or(false) {
        return Err("xterm.js did not load".into()); // i18n-ignore — dev diagnostic
    }
    Ok(())
}

/// Put xterm's stylesheet where `el` can see it, once: windows live in a shadow root, which a
/// stylesheet in the document's head does not reach.
fn ensure_styled(el: &web_sys::HtmlElement) -> Result<(), String> {
    const MARK: &str = "data-xterm-css";
    let root = el.get_root_node();
    let (holder, query): (web_sys::Node, Option<web_sys::Element>) =
        if let Some(shadow) = root.dyn_ref::<web_sys::ShadowRoot>() {
            (shadow.clone().into(), shadow.query_selector(&format!("style[{MARK}]")).ok().flatten())
        } else {
            let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?; // i18n-ignore — dev diagnostic
            let head = doc.head().ok_or("no head")?; // i18n-ignore — dev diagnostic
            (head.into(), doc.query_selector(&format!("style[{MARK}]")).ok().flatten())
        };
    if query.is_some() {
        return Ok(());
    }
    let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?; // i18n-ignore — dev diagnostic
    let style = doc.create_element("style").map_err(|e| format!("{e:?}"))?;
    style.set_attribute(MARK, "").map_err(|e| format!("{e:?}"))?;
    style.set_text_content(Some(XTERM_CSS));
    holder.append_child(&style).map_err(|e| format!("{e:?}"))?;
    Ok(())
}

/// A theme colour (`var(--token,#default)`, as `theme.rs` writes them) resolved on this page: xterm
/// draws colours it can parse, and a `var(…)` is not one.
fn resolve(style: &Option<web_sys::CssStyleDeclaration>, var: &str) -> String {
    let inner = var.trim_start_matches("var(").trim_end_matches(')');
    let (name, default) = inner.split_once(',').unwrap_or((inner, ""));
    style
        .as_ref()
        .and_then(|s| s.get_property_value(name.trim()).ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.trim().to_string())
}

fn page_style() -> Option<web_sys::CssStyleDeclaration> {
    web_sys::window()
        .and_then(|w| w.document().and_then(|d| d.document_element()).and_then(|e| w.get_computed_style(&e).ok().flatten()))
}

fn set(o: &js_sys::Object, k: &str, v: JsValue) {
    let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), &v);
}

/// The theme's terminal palette (`theme::TERM_*`, the tokens the window drew with before), resolved now.
fn palette(style: &Option<web_sys::CssStyleDeclaration>) -> js_sys::Object {
    use crate::shell::dom::theme::{TERM_ANSI, TERM_BG, TERM_FG};
    let theme = js_sys::Object::new();
    set(&theme, "background", resolve(style, TERM_BG).into());
    set(&theme, "foreground", resolve(style, TERM_FG).into());
    set(&theme, "cursor", resolve(style, TERM_FG).into());
    const ANSI: [&str; 16] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white", // i18n-ignore — xterm theme keys
        "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightMagenta", "brightCyan", "brightWhite", // i18n-ignore — xterm theme keys
    ];
    for (name, var) in ANSI.iter().zip(TERM_ANSI) {
        set(&theme, name, resolve(style, var).into());
    }
    theme
}

/// xterm's options: the palette, its monospace font, and a scrollback.
fn options() -> JsValue {
    use crate::shell::dom::theme::TERM_FONT;
    let style = page_style();
    let o = js_sys::Object::new();
    set(&o, "theme", palette(&style).into());
    set(&o, "fontFamily", resolve(&style, TERM_FONT).into());
    set(&o, "fontSize", 13.into());
    set(&o, "scrollback", 2000.into());
    set(&o, "cursorBlink", true.into());
    o.into()
}

/// ⭐ **One terminal screen on the page.** Opened into an element; dropped, it disposes xterm and
/// its listeners.
pub struct Xterm {
    parent: web_sys::HtmlElement,
    term: JsTerminal,
    fit: FitAddon,
    subscriptions: Vec<Disposable>,
    _closures: (Closure<dyn FnMut(String)>, Closure<dyn FnMut(String)>, Closure<dyn FnMut(JsValue)>),
    /// Re-reads the palette when the app theme changes ([`THEME_CHANGE_EVENT`]): xterm draws resolved colours, so
    /// an open screen kept the old theme's until it was reopened (operator 12-20 audit). Removed on drop.
    on_theme: Closure<dyn FnMut()>,
}

impl Xterm {
    /// Open a screen in `parent`. `on_input` gets what a person typed or pasted, as the bytes a
    /// shell expects; `on_resize` gets the size in cells whenever it changes.
    pub fn open(
        parent: &web_sys::HtmlElement,
        on_input: impl Fn(&[u8]) + 'static,
        on_resize: impl Fn(u16, u16) + 'static,
    ) -> Result<Xterm, String> {
        ensure_loaded()?;
        ensure_styled(parent)?;
        let term: JsTerminal = construct(TERMINAL_CLASS, &js_sys::Array::of1(&options()))?.unchecked_into();
        let fit: FitAddon = construct(FIT_CLASS, &js_sys::Array::new())?.unchecked_into();
        term.load_addon(&fit);
        term.open(parent);

        let on_input = std::rc::Rc::new(on_input);
        let typed = on_input.clone();
        let data = Closure::wrap(Box::new(move |s: String| typed(s.as_bytes())) as Box<dyn FnMut(String)>);
        // `onBinary`: bytes outside UTF-8 (some mouse reports), one per character.
        let binary = Closure::wrap(Box::new(move |s: String| {
            let bytes: Vec<u8> = s.chars().map(|c| c as u32 as u8).collect();
            on_input(&bytes)
        }) as Box<dyn FnMut(String)>);
        let resized = Closure::wrap(Box::new(move |size: JsValue| {
            let get = |k: &str| js_sys::Reflect::get(&size, &JsValue::from_str(k)).ok().and_then(|v| v.as_f64());
            if let (Some(cols), Some(rows)) = (get("cols"), get("rows")) {
                on_resize(cols as u16, rows as u16);
            }
        }) as Box<dyn FnMut(JsValue)>);
        let subscriptions = vec![term.on_data(&data), term.on_binary(&binary), term.on_resize(&resized)];
        let on_theme = {
            let term: JsTerminal = term.clone().unchecked_into();
            Closure::wrap(Box::new(move || {
                let live = term.live_options();
                let _ = js_sys::Reflect::set(&live, &JsValue::from_str("theme"), &palette(&page_style()).into());
            }) as Box<dyn FnMut()>)
        };
        if let Some(w) = web_sys::window() {
            let _ = w.add_event_listener_with_callback(THEME_CHANGE_EVENT, on_theme.as_ref().unchecked_ref());
        }
        Ok(Xterm { parent: parent.clone(), term, fit, subscriptions, _closures: (data, binary, resized), on_theme })
    }

    /// What the program printed.
    pub fn write(&self, bytes: &[u8]) {
        self.term.write(&js_sys::Uint8Array::from(bytes));
    }

    /// Fit the screen to its element, in whole cells; a change reaches `on_resize`.
    pub fn fit(&self) {
        self.fit.fit();
    }

    /// What the screen allows a predicted key (`views::terminal::predict`): is a full-screen program on the
    /// alternate screen, and does the cursor's line have room for `ahead + 1` more characters without pushing any
    /// off its right edge. Read through xterm's `buffer.active` (its public API); unreadable ⇒ no room.
    pub fn screen_for_prediction(&self, ahead: usize) -> crate::shell::views::terminal::predict::Screen {
        use crate::shell::views::terminal::predict::Screen;
        let get = |o: &JsValue, k: &str| js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED);
        let no = Screen { alternate: true, room: false };
        let buffers = get(self.term.as_ref(), "buffer");
        let active = get(&buffers, "active");
        if active.is_undefined() {
            return no;
        }
        let alternate = get(&active, "type").as_string().is_some_and(|t| t == "alternate"); // i18n-ignore — xterm's value
        let x = get(&active, "cursorX").as_f64().unwrap_or(f64::MAX) as usize;
        let y = get(&active, "cursorY").as_f64().unwrap_or(0.0) + get(&active, "baseY").as_f64().unwrap_or(0.0);
        let used = js_sys::Reflect::get(&active, &JsValue::from_str("getLine"))
            .ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
            .and_then(|f| f.call1(&active, &JsValue::from_f64(y)).ok())
            .filter(|l| !l.is_undefined())
            .and_then(|line| {
                let f = js_sys::Reflect::get(&line, &JsValue::from_str("translateToString")).ok()?;
                let f: js_sys::Function = f.dyn_into().ok()?;
                f.call1(&line, &JsValue::TRUE).ok()?.as_string()
            })
            .map_or(usize::MAX, |s| s.chars().count());
        let cols = self.term.cols() as usize;
        Screen { alternate, room: x.max(used).saturating_add(ahead + 2) < cols }
    }

    /// The size now, in cells.
    pub fn size(&self) -> (u16, u16) {
        (self.term.cols(), self.term.rows())
    }

    /// Take the keyboard without scrolling the page: xterm reads keys from a textarea of its own.
    pub fn take_focus(&self) {
        let input = self.parent.query_selector("textarea").ok().flatten();
        if let Some(input) = input.and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
            crate::shell::dom::util::focus_in_place(&input);
        }
    }
}

impl Drop for Xterm {
    fn drop(&mut self) {
        if let Some(w) = web_sys::window() {
            let _ = w.remove_event_listener_with_callback(THEME_CHANGE_EVENT, self.on_theme.as_ref().unchecked_ref());
        }
        for s in &self.subscriptions {
            s.release();
        }
        self.term.dispose();
    }
}
