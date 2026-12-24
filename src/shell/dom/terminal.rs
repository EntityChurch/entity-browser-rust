//! **Terminal** window DOM (`B-375`): a status line, and the screen.
//!
//! The screen is a [`Pane`]: one element per open shell, kept across redraws (`morph::KEEP`, keyed
//! by the session) and repainted by the session's own output, not by a window redraw — output
//! arrives tens of times a second and a redraw would rebuild everything else with it. The pane owns
//! its listeners (keys, paste, the size observer) for exactly as long as it lives, so a redraw's
//! closure sweep never frees one the kept element still calls.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::domain::terminal::{Notice, Session, State};
use crate::shell::dom::components;
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::dom::xterm::Xterm;
use crate::shell::views::terminal::echo::{Echo, EchoClock};
use crate::shell::views::terminal::predict::{Predictor, EXPIRE_MS, SLOW_ECHO_MS};
use crate::shell::views::terminal::{Offer, HANG_UP_EVENT, OPEN_EVENT};

/// One open shell's screen on the page: an element kept across redraws, and the xterm inside it,
/// opened the first time the element is on the page (it measures its cells there).
pub struct Pane {
    session: Rc<Session>,
    /// Each keystroke to the first output after it (`B-426`): what the status line says of this link.
    echo: Rc<RefCell<EchoClock>>,
    /// Keys drawn before their echo comes back, on a slow link (`B-426`, mosh's prediction).
    predict: RefCell<Predictor>,
    me: std::rc::Weak<Pane>,
    /// Takes unconfirmed guesses back ([`Predictor::expire`]); scheduled after each guess.
    _on_expire: Closure<dyn FnMut()>,
    screen: Element,
    term: RefCell<Option<Xterm>>,
    observer: Option<web_sys::ResizeObserver>,
    _on_resize: Option<Closure<dyn FnMut()>>,
}

impl Pane {
    pub fn new(session: Rc<Session>) -> Rc<Pane> {
        let screen = util::create_element("div");
        util::set_attr(&screen, "style", theme::TERM_SCREEN);
        util::set_attr(&screen, "data-field", "terminal-screen");
        util::set_attr(&screen, "data-key", &format!("term-screen:{}", session.key())); // i18n-ignore — a key
        util::set_attr(&screen, crate::shell::dom::morph::KEEP, "");
        Rc::new_cyclic(|me: &std::rc::Weak<Pane>| {
            // The element's size changed: fit xterm to it, which reports the cells to the session.
            let resizing = me.clone();
            let on_resize = Closure::wrap(Box::new(move || {
                let Some(p) = resizing.upgrade() else { return };
                let opened = p.term.borrow().is_some();
                if opened {
                    if let Some(t) = p.term.borrow().as_ref() {
                        t.fit();
                    }
                } else {
                    p.open();
                }
            }) as Box<dyn FnMut()>);
            let observer = web_sys::ResizeObserver::new(on_resize.as_ref().unchecked_ref()).ok();
            if let Some(o) = &observer {
                o.observe(&screen);
            }
            let expiring = me.clone();
            let on_expire = Closure::wrap(Box::new(move || {
                let Some(p) = expiring.upgrade() else { return };
                let undo = p.predict.borrow_mut().expire(crate::base::clock::now_ms());
                if !undo.is_empty() {
                    if let Some(t) = p.term.borrow().as_ref() {
                        t.write(&undo);
                    }
                }
            }) as Box<dyn FnMut()>);
            Pane {
                session,
                echo: Rc::default(),
                predict: RefCell::default(),
                me: me.clone(),
                _on_expire: on_expire,
                screen,
                term: RefCell::new(None),
                observer,
                _on_resize: Some(on_resize),
            }
        })
    }

    pub fn is_for(&self, session: &Rc<Session>) -> bool {
        Rc::ptr_eq(&self.session, session)
    }

    /// Open xterm in the element, once it is on the page, and show what the shell printed so far.
    fn open(&self) {
        if self.term.borrow().is_some() || !self.screen.is_connected() {
            return;
        }
        let Some(el) = self.screen.dyn_ref::<web_sys::HtmlElement>() else { return };
        let (typing, echo, me) = (self.session.clone(), self.echo.clone(), self.me.clone());
        let sizing = self.session.clone();
        let on_keys = move |bytes: &[u8]| {
            let now = crate::base::clock::now_ms();
            echo.borrow_mut().typed(now);
            typing.type_bytes(bytes);
            if let Some(p) = me.upgrade() {
                p.predicted(bytes, now);
            }
        };
        match Xterm::open(el, on_keys, move |cols, rows| sizing.resize(cols, rows)) {
            Ok(t) => {
                t.write(&self.session.output_so_far());
                t.fit();
                let (cols, rows) = t.size();
                self.session.resize(cols, rows);
                *self.term.borrow_mut() = Some(t);
            }
            Err(e) => tracing::warn!(error = %e, "terminal: the screen did not open"),
        }
    }

    /// A key was typed: on a slow link, draw it at once (`predict`), and take it back if no echo confirms it.
    fn predicted(&self, bytes: &[u8], now: f64) {
        let term = self.term.borrow();
        let Some(t) = term.as_ref() else { return };
        let slow = self.echo.borrow().echo().is_some_and(|e| e.ms >= SLOW_ECHO_MS);
        let ahead = self.predict.borrow().pending();
        let draw = self.predict.borrow_mut().typed(bytes, t.screen_for_prediction(ahead), slow, now);
        if draw.is_empty() {
            return;
        }
        t.write(&draw);
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(
                self._on_expire.as_ref().unchecked_ref(),
                EXPIRE_MS as i32 + 10,
            );
        }
    }

    /// ⭐ **What the program printed**, onto the screen (`pushed`: the doorbell carried it), with any keys drawn
    /// ahead of it taken back first ([`Predictor::output`]). Returns whether the echo the status line shows moved.
    pub fn write(&self, bytes: &[u8], pushed: bool) -> bool {
        match self.term.borrow().as_ref() {
            Some(t) => t.write(&self.predict.borrow_mut().output(bytes)),
            None => return false,
        }
        self.echo.borrow_mut().shown(crate::base::clock::now_ms(), pushed)
    }

    /// How long a keystroke takes to come back on this link, once there are enough to say.
    pub fn echo(&self) -> Option<Echo> {
        self.echo.borrow().echo()
    }

    fn take_focus(&self) {
        if let Some(t) = self.term.borrow().as_ref() {
            t.take_focus();
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        if let Some(o) = &self.observer {
            o.disconnect();
        }
    }
}

/// Draw the window: the status line, then the screen of the open shell, if any. `name` is how a
/// peer is shown (`views::display_name`), never its key (operator 12-15 (d)).
pub fn render(
    container: &Element,
    ctx: &DomCtx,
    session: Option<&Rc<Session>>,
    pane: &Rc<RefCell<Option<Rc<Pane>>>>,
    offers: &[Offer],
    name: &dyn Fn(&str) -> String,
) {
    use crate::i18n::t;
    util::clear_children(container);
    let body = util::create_element("div");
    util::set_attr(&body, "style", theme::TERM_BODY);
    util::set_attr(&body, "data-field", "terminal");

    let status = util::create_element("div");
    util::set_attr(&status, "style", theme::ROW_INLINE);
    match session {
        // ⭐ **Every computer that offers a shell, one row each** (operator 12-21 (r): two desktops connected, the
        // window offered only the first — it drew `offers.first()`).
        None if offers.is_empty() => util::append(&body, &components::empty(&t("terminal.none", &[]))),
        None => {
            for o in offers {
                let row = util::create_element("div");
                util::set_attr(&row, "style", theme::ROW_INLINE);
                util::set_attr(&row, "data-field", "terminal-offer");
                util::set_attr(&row, "data-host", &o.host);
                let line = util::create_element("span");
                util::set_text(&line, &t("terminal.on_host", &[("program", &o.program), ("peer", &name(&o.host))]));
                util::append(&row, &line);
                util::append(
                    &row,
                    &components::button_value(
                        ctx,
                        &t("terminal.open", &[]),
                        components::ButtonKind::Primary,
                        OPEN_EVENT,
                        &format!("{}\u{1f}{}", o.host, o.program),
                    ),
                );
                util::append(&body, &row);
            }
        }
        Some(s) => {
            let line = util::create_element("span");
            util::set_text(&line, &t("terminal.on_host", &[("program", s.program()), ("peer", &name(s.host()))]));
            util::append(&status, &line);
            let state = s.state();
            let word = match &state {
                State::Opening => t("terminal.opening", &[]),
                State::Running => t("terminal.running", &[]),
                State::Ended(how) => t("terminal.ended", &[("how", how)]),
                State::Failed(why) => t("terminal.failed", &[("why", &why.to_string())]),
            };
            let mark = util::create_element("span");
            util::set_attr(&mark, "style", theme::HINT);
            util::set_text(&mark, &word);
            util::set_attr(&mark, "data-state", match &state {
                State::Opening => "opening",
                State::Running => "running",
                State::Ended(_) => "ended",
                State::Failed(_) => "failed",
            });
            util::append(&status, &mark);
            let echo = pane.borrow().as_ref().filter(|p| p.is_for(s)).and_then(|p| p.echo());
            if let (State::Running, Some(e)) = (&state, echo) {
                let line = util::create_element("span");
                util::set_attr(&line, "style", theme::HINT);
                util::set_attr(&line, "data-field", "terminal-echo");
                util::set_attr(&line, "data-road", if e.pushed { "pushed" } else { "read" });
                util::set_attr(&line, "title", &t("terminal.echo_hint", &[]));
                let ms = e.ms.to_string();
                util::set_text(&line, &t(if e.pushed { "terminal.echo" } else { "terminal.echo_read" }, &[("ms", &ms)]));
                util::append(&status, &line);
            }
            match &state {
                State::Running => util::append(
                    &status,
                    &components::button(ctx, &t("terminal.hang_up", &[]), components::ButtonKind::Small, HANG_UP_EVENT),
                ),
                State::Ended(_) | State::Failed(_) => {
                    // Again on THIS computer only: another one is a row of its own once this shell is closed.
                    if let Some(o) = offers.iter().find(|o| o.host == s.host()) {
                        util::append(
                            &status,
                            &components::button_value(
                                ctx,
                                &t("terminal.open_again", &[]),
                                components::ButtonKind::Small,
                                OPEN_EVENT,
                                &format!("{}\u{1f}{}", o.host, o.program),
                            ),
                        );
                    }
                }
                State::Opening => {}
            }
        }
    }
    util::append(&body, &status);
    if let Some(notice) = session.and_then(|s| s.notice()) {
        let text = match notice {
            Notice::Missed => t("terminal.missed", &[]),
            Notice::InputFailed(why) => t("terminal.input_failed", &[("why", &why)]),
            Notice::IdleHangup => t("terminal.idle_hangup", &[]),
            Notice::OutputRefused(why) => t("terminal.output_refused", &[("why", &why)]),
        };
        util::append(&body, &components::hint_line(&text));
    }

    let mut shown = None;
    if let Some(s) = session {
        let mut held = pane.borrow_mut();
        if !matches!(held.as_ref(), Some(p) if p.is_for(s)) {
            *held = Some(Pane::new(s.clone()));
        }
        let p = held.as_ref().expect("just set").clone();
        if p.screen.is_connected() {
            // On the page already: an empty kept twin, which the redraw leaves as the live one is.
            let twin = util::create_element("div");
            util::set_attr(&twin, "data-key", &format!("term-screen:{}", s.key())); // i18n-ignore — a key
            util::set_attr(&twin, crate::shell::dom::morph::KEEP, "");
            util::append(&body, &twin);
        } else {
            util::append(&body, &p.screen);
            shown = Some((p, matches!(s.state(), State::Opening | State::Running)));
        }
    }
    util::append(container, &body);
    // On the page now, if the container is: open the screen here; otherwise the size observer does
    // when it first lays out.
    if let Some((p, live)) = shown {
        p.open();
        if live {
            p.take_focus();
        }
    }
}
