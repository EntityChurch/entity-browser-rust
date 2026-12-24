//! ⭐ **CodeMirror 5, vendored and isolated** (`B-374`): the repository file viewer's screen — a
//! read-only editor, so a file shows with its language's colours, line numbers, folding, bracket
//! matching and search (Ctrl-F).
//!
//! The editor is CodeMirror 5.65.21 with the modes and addons in `vendor/codemirror/` (version,
//! upstream paths and digests in `vendor/codemirror/VERSION`; the tarball entity-apps' code editor
//! pins), embedded here and put on the page the first time a file is shown. No npm, no fetch, no
//! service-worker path: the bytes are in the wasm.
//!
//! ⛔ **This module is the whole boundary**: text and a file name in ([`CodeView::show`]), an element
//! out ([`CodeView::element`]). The mode is CodeMirror's own `findModeByFileName`, so which language a
//! file is stays CodeMirror's table. Nothing else of CodeMirror's API leaves this file, so replacing
//! it touches nothing but this file.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// The global CodeMirror's script defines.
const GLOBAL: &str = "CodeMirror"; // i18n-ignore — a JS global's name

/// Load order: the editor, then the addons and base modes others build on, then the rest.
const SCRIPTS: &[&str] = &[
    include_str!("../../../vendor/codemirror/codemirror.js"),
    include_str!("../../../vendor/codemirror/addon-simple.js"),
    include_str!("../../../vendor/codemirror/addon-overlay.js"),
    include_str!("../../../vendor/codemirror/addon-matchbrackets.js"),
    include_str!("../../../vendor/codemirror/addon-active-line.js"),
    include_str!("../../../vendor/codemirror/addon-foldcode.js"),
    include_str!("../../../vendor/codemirror/addon-foldgutter.js"),
    include_str!("../../../vendor/codemirror/addon-brace-fold.js"),
    include_str!("../../../vendor/codemirror/addon-indent-fold.js"),
    include_str!("../../../vendor/codemirror/addon-xml-fold.js"),
    include_str!("../../../vendor/codemirror/addon-markdown-fold.js"),
    include_str!("../../../vendor/codemirror/addon-comment-fold.js"),
    include_str!("../../../vendor/codemirror/addon-searchcursor.js"),
    include_str!("../../../vendor/codemirror/addon-dialog.js"),
    include_str!("../../../vendor/codemirror/addon-search.js"),
    include_str!("../../../vendor/codemirror/mode-meta.js"),
    include_str!("../../../vendor/codemirror/mode-xml.js"),
    include_str!("../../../vendor/codemirror/mode-javascript.js"),
    include_str!("../../../vendor/codemirror/mode-css.js"),
    include_str!("../../../vendor/codemirror/mode-htmlmixed.js"),
    include_str!("../../../vendor/codemirror/mode-markdown.js"),
    include_str!("../../../vendor/codemirror/mode-gfm.js"),
    include_str!("../../../vendor/codemirror/mode-python.js"),
    include_str!("../../../vendor/codemirror/mode-shell.js"),
    include_str!("../../../vendor/codemirror/mode-clike.js"),
    include_str!("../../../vendor/codemirror/mode-rust.js"),
    include_str!("../../../vendor/codemirror/mode-go.js"),
    include_str!("../../../vendor/codemirror/mode-yaml.js"),
    include_str!("../../../vendor/codemirror/mode-sql.js"),
    include_str!("../../../vendor/codemirror/mode-toml.js"),
    include_str!("../../../vendor/codemirror/mode-diff.js"),
    include_str!("../../../vendor/codemirror/mode-properties.js"),
    include_str!("../../../vendor/codemirror/mode-dockerfile.js"),
    include_str!("../../../vendor/codemirror/mode-lua.js"),
    include_str!("../../../vendor/codemirror/mode-ruby.js"),
    include_str!("../../../vendor/codemirror/mode-cmake.js"),
];

const STYLES: &[&str] = &[
    include_str!("../../../vendor/codemirror/codemirror.css"),
    include_str!("../../../vendor/codemirror/addon-foldgutter.css"),
    include_str!("../../../vendor/codemirror/addon-dialog.css"),
    THEME,
];

/// The `entity` theme: CodeMirror's token classes on the app's theme tokens, so a file reads in
/// every theme the app has. Each colour is a token with its fallback (`REFERENCE-THEMING`).
///
/// ⚠ **The active line is banded only while the viewer has focus.** A read-only file opens with
/// its cursor on line 1, so the band sat on line 1 of every file, unasked. In Gruvbox Dark the band
/// is its `--surface-hover`, and a comment on it measured 2.4:1 (operator 12-21: *"Gruvbox … the code view.
/// Coloring"*).
///
/// ⚠ **Known and open:** the token colours are the app's STATUS tokens, not a syntax palette, so
/// some themes give two roles one colour (Gruvbox Dark: keyword = number; Monokai: keyword =
/// string), and `--text-faint` comments sit under 3:1 in most of them.
const THEME: &str = "
.CodeMirror { height: 100%; font-family: var(--font-mono, monospace); font-size: var(--fs-base, 13px);
  background: var(--surface-sunken, #10101a); color: var(--text, #e0e0e0); }
.cm-s-entity .CodeMirror-gutters { background: var(--surface, #16161f); border-inline-end: 1px solid var(--border, #2a2a3a); }
.cm-s-entity .CodeMirror-linenumber, .cm-s-entity .CodeMirror-foldgutter { color: var(--text-faint, #5a5a6a); }
.cm-s-entity .CodeMirror-cursor { border-left-color: var(--text, #e0e0e0); }
.cm-s-entity .CodeMirror-activeline-background { background: transparent; }
.cm-s-entity.CodeMirror-focused .CodeMirror-activeline-background { background: var(--surface-hover, #1d1d28); }
.cm-s-entity .CodeMirror-selected, .cm-s-entity.CodeMirror-focused .CodeMirror-selected { background: var(--selected-bg, #2a3550); }
.cm-s-entity .CodeMirror-matchingbracket { color: var(--accent-green, #4caf50) !important; text-decoration: underline; }
.cm-s-entity .cm-keyword, .cm-s-entity .cm-tag { color: var(--accent, #7aa2f7); }
.cm-s-entity .cm-def, .cm-s-entity .cm-variable-2, .cm-s-entity .cm-type, .cm-s-entity .cm-variable-3 { color: var(--status-info, #7dcfff); }
.cm-s-entity .cm-string, .cm-s-entity .cm-string-2 { color: var(--status-ok, #9ece6a); }
.cm-s-entity .cm-number, .cm-s-entity .cm-atom, .cm-s-entity .cm-builtin { color: var(--status-warn, #e0af68); }
.cm-s-entity .cm-comment, .cm-s-entity .cm-meta { color: var(--text-faint, #5a5a6a); }
.cm-s-entity .cm-attribute, .cm-s-entity .cm-property, .cm-s-entity .cm-qualifier { color: var(--accent-2, #bb9af7); }
.cm-s-entity .cm-operator, .cm-s-entity .cm-bracket { color: var(--text-muted, #a0a0b0); }
.cm-s-entity .cm-header { color: var(--accent, #7aa2f7); font-weight: bold; }
.cm-s-entity .cm-link { color: var(--accent, #7aa2f7); text-decoration: underline; }
.cm-s-entity .cm-error { color: var(--status-err, #f7768e); }
.cm-s-entity .cm-positive { color: var(--status-ok, #9ece6a); }
.cm-s-entity .cm-negative { color: var(--status-err, #f7768e); }
.CodeMirror-dialog { background: var(--surface-header, #1a1a24); color: var(--text, #e0e0e0); }
.CodeMirror-dialog input { color: var(--text, #e0e0e0); }
"; // i18n-ignore — a stylesheet

#[wasm_bindgen]
extern "C" {
    /// A CodeMirror instance, made by [`construct`].
    #[derive(Clone)]
    type JsCodeMirror;
    #[wasm_bindgen(method, js_name = setValue)]
    fn set_value(this: &JsCodeMirror, text: &str);
    #[wasm_bindgen(method, js_name = setOption)]
    fn set_option(this: &JsCodeMirror, name: &str, value: &JsValue);
    #[wasm_bindgen(method, js_name = getWrapperElement)]
    fn wrapper(this: &JsCodeMirror) -> web_sys::HtmlElement;
    #[wasm_bindgen(method)]
    fn refresh(this: &JsCodeMirror);
}

/// A read-only editor showing one file. Kept by its window across redraws: its element is moved
/// into each new frame, so scroll, folds and a search survive a rebuild.
pub struct CodeView {
    cm: JsCodeMirror,
    shown: String,
}

impl CodeView {
    /// A viewer. Its element is the caller's to place ([`Self::element`]); [`Self::placed`] once it
    /// has been, which styles it where it landed.
    pub fn new() -> Result<CodeView, String> {
        ensure_loaded()?;
        let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?; // i18n-ignore — dev diagnostic
        let holder: web_sys::HtmlElement =
            doc.create_element("div").map_err(|e| format!("{e:?}"))?.unchecked_into();
        let cm = construct(&holder, &options())?;
        Ok(CodeView {
            cm,
            shown: String::new(),
        })
    }

    /// Show `text` as the file `name`, coloured by the language CodeMirror's table gives its name.
    /// `key` names what is shown (the version and the path): asked again for the same one, nothing
    /// changes, so a redraw keeps the reader's place.
    pub fn show(&mut self, key: &str, name: &str, text: &str) {
        if self.shown == key {
            return;
        }
        self.cm.set_option("mode", &mode_for(name));
        self.cm.set_value(text);
        self.shown = key.to_string();
    }

    /// ⭐ **Long lines wrap, or scroll sideways** — the person's choice, which the window keeps
    /// (operator 12-23: *"should be up to the user"*). Asked again with the same answer, nothing
    /// happens (CodeMirror's `setOption` returns early), so a redraw keeps the reader's place.
    pub fn set_wrap(&self, on: bool) {
        self.cm.set_option("lineWrapping", &JsValue::from_bool(on));
    }

    /// Re-measure, for its frame's owner to call when the frame changes size (CodeMirror measures
    /// its viewport only when told; a window resized by the person tells it nothing).
    ///
    /// ⭐ **Narrow, or under a finger, the line numbers scroll with the code** (operator 12-23: *"when
    /// you scroll left and right, the numbers of the lines flip and flop"*). CodeMirror 5 holds its
    /// gutter still by moving every line's number in script on each `scroll` event
    /// (`alignHorizontally`); a touch scroll runs on the compositor ahead of those events, so the
    /// numbers lag and snap back. Unpinned (`fixedGutter: false`) they are plain content and cannot
    /// lag. A wide window under a mouse keeps them pinned.
    pub fn refresher(&self) -> impl Fn() + 'static {
        let cm = self.cm.clone();
        move || {
            let width = cm.wrapper().client_width();
            let pinned = width >= crate::shell::windowing::windowing_mode::NARROW_CONTENT_PX as i32 && !coarse_pointer();
            cm.set_option("fixedGutter", &JsValue::from_bool(pinned));
            cm.refresh()
        }
    }

    /// The editor's element, to put into the window's frame.
    pub fn element(&self) -> web_sys::HtmlElement {
        self.cm.wrapper()
    }

    /// ⭐ **The element was just put into a frame being drawn**: once the redraw has put that frame
    /// on the page, give it CodeMirror's stylesheet where it can see it and re-measure.
    ///
    /// ⛔ **Not while the frame is being drawn** (operator 12-15: *"the code view of the file is
    /// busted"*). A window is drawn off the page and then reconciled into its shadow root, so at
    /// draw time the element's root is no shadow root: the stylesheet went into the document's head,
    /// which a shadow root does not see, and CodeMirror drew with no CSS at all, in every browser.
    pub fn placed(&self) {
        let (el, cm) = (self.element(), self.cm.clone());
        let cb = Closure::once_into_js(move || {
            let el = crate::shell::dom::morph::live(&el);
            if !el.is_connected() {
                return;
            }
            if let Err(why) = ensure_styled(&el) {
                tracing::warn!(error = %why, "code view: stylesheet not placed");
            }
            cm.refresh();
        });
        if let Some(win) = web_sys::window() {
            win.queue_microtask(cb.unchecked_ref());
        }
    }
}

/// `CodeMirror(parent, options)`: the global CodeMirror's script put on the page.
fn construct(parent: &web_sys::HtmlElement, options: &JsValue) -> Result<JsCodeMirror, String> {
    let f: js_sys::Function = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str(GLOBAL))
        .map_err(|e| format!("{e:?}"))?
        .dyn_into()
        .map_err(|_| "CodeMirror is not a function".to_string())?; // i18n-ignore — dev diagnostic
    f.call2(&JsValue::NULL, parent, options)
        .map(|v| v.unchecked_into())
        .map_err(|e| format!("{e:?}"))
}

/// The mode for a file name, from CodeMirror's own table (`mode/meta.js`); plain text when it has
/// none. A MIME where the table gives one, so `clike` picks its language.
fn mode_for(name: &str) -> JsValue {
    let global = js_sys::global();
    let cm = js_sys::Reflect::get(&global, &JsValue::from_str(GLOBAL)).unwrap_or(JsValue::UNDEFINED);
    let find = js_sys::Reflect::get(&cm, &JsValue::from_str("findModeByFileName"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    let info = find.and_then(|f| f.call1(&cm, &JsValue::from_str(name)).ok());
    let Some(info) = info.filter(|i| i.is_object()) else {
        return JsValue::NULL;
    };
    let mime = js_sys::Reflect::get(&info, &JsValue::from_str("mime")).unwrap_or(JsValue::UNDEFINED);
    if mime.is_string() {
        mime
    } else {
        js_sys::Reflect::get(&info, &JsValue::from_str("mode")).unwrap_or(JsValue::NULL)
    }
}

/// Is the page driven by a finger (`(pointer: coarse)`): a phone or a tablet, whatever its width.
fn coarse_pointer() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(pointer: coarse)").ok().flatten()) // i18n-ignore — a media query
        .map(|m| m.matches())
        .unwrap_or(false)
}

fn options() -> JsValue {
    let o = js_sys::Object::new();
    let set = |k: &str, v: JsValue| {
        let _ = js_sys::Reflect::set(&o, &JsValue::from_str(k), &v);
    };
    set("readOnly", JsValue::TRUE);
    set("lineNumbers", JsValue::TRUE);
    set("theme", JsValue::from_str("entity"));
    set("matchBrackets", JsValue::TRUE);
    set("styleActiveLine", JsValue::TRUE);
    set("foldGutter", JsValue::TRUE);
    // Before the first measure: a phone never draws one frame with the numbers pinned.
    set("fixedGutter", JsValue::from_bool(!coarse_pointer()));
    let gutters = js_sys::Array::of2(
        &JsValue::from_str("CodeMirror-linenumbers"),
        &JsValue::from_str("CodeMirror-foldgutter"),
    );
    set("gutters", gutters.into());
    o.into()
}

/// Put CodeMirror's scripts on the page once. An inline script runs as it is inserted, so each is
/// there on return.
fn ensure_loaded() -> Result<(), String> {
    let global = js_sys::global();
    if js_sys::Reflect::has(&global, &JsValue::from_str(GLOBAL)).unwrap_or(false) {
        return Ok(());
    }
    let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?; // i18n-ignore — dev diagnostic
    let head = doc.head().ok_or("no head")?; // i18n-ignore — dev diagnostic
    for code in SCRIPTS {
        let script = doc.create_element("script").map_err(|e| format!("{e:?}"))?;
        script.set_text_content(Some(code));
        head.append_child(&script).map_err(|e| format!("{e:?}"))?;
    }
    if !js_sys::Reflect::has(&global, &JsValue::from_str(GLOBAL)).unwrap_or(false) {
        return Err("CodeMirror did not load".into()); // i18n-ignore — dev diagnostic
    }
    Ok(())
}

/// Put the stylesheets where `el` can see them, once: windows live in a shadow root, which a
/// stylesheet in the document's head does not reach.
fn ensure_styled(el: &web_sys::Element) -> Result<(), String> {
    const MARK: &str = "data-codemirror-css";
    let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?; // i18n-ignore — dev diagnostic
    let root = el.get_root_node();
    let (holder, present): (web_sys::Node, bool) = if let Some(shadow) = root.dyn_ref::<web_sys::ShadowRoot>() {
        (shadow.clone().into(), shadow.query_selector(&format!("style[{MARK}]")).ok().flatten().is_some())
    } else {
        let head = doc.head().ok_or("no head")?; // i18n-ignore — dev diagnostic
        (head.into(), doc.query_selector(&format!("style[{MARK}]")).ok().flatten().is_some())
    };
    if present {
        return Ok(());
    }
    let style = doc.create_element("style").map_err(|e| format!("{e:?}"))?;
    style.set_attribute(MARK, "").map_err(|e| format!("{e:?}"))?;
    style.set_text_content(Some(&STYLES.concat()));
    holder.append_child(&style).map_err(|e| format!("{e:?}"))?;
    Ok(())
}
