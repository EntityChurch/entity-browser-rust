//! ⭐ **The User Guide window** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5, `B-391`) — opened from the top
//! bar's *User Guide* button, beside the bell (ruled 12-17 (o)), and from the menu and the palette like any window.
//!
//! The pages are data (`crate::shell::guide`); this window only keeps **which page is open** and what is typed in
//! its search box. A step's *Open …* button pushes the palette's own road (`Action::PaletteRun`) from the DOM, so
//! the Guide runs commands without holding one.
//!
//! **Two durable facts: the page, and whether the person turned the shell on** ([`GuideViewState`], `D29`) — a
//! reload comes back to the topic a person was reading, and a person who opted into the shell is not asked again. The search text is the box's draft, kept for this session only: what a person typed into a search is
//! not something they expect back (`REFERENCE-WHERE-STATE-LIVES`, *exempt*).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use entity_entity::Entity;

use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::action::Action;
use crate::shell::guide::Page;
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

pub const TYPE_NAME: &str = "User Guide"; // i18n-ignore — identity key; display via window.user_guide

/// Go to a page: the value is [`Page::key`].
pub const PAGE_EVENT: &str = "guide_page";
/// The search box changed: the value is what is typed.
pub const SEARCH_EVENT: &str = "guide_search";
/// Enter in the search box: the value is what is typed.
pub const SEARCH_ENTER_EVENT: &str = "guide_search_enter";
/// *Back*: up one level ([`GuideWindow::handle_action`]).
pub const BACK_EVENT: &str = "guide_back";
/// *Show / Hide shell commands*: the value is `on` or `off`.
pub const SHELL_EVENT: &str = "guide_shell";
/// The search box's draft id.
pub const SEARCH_FIELD: &str = "guide-search";

/// Entity type of this window's view-state — the discriminator that keeps another window's state, left at a
/// reused window id, out (AP42).
pub const STATE_TYPE: &str = "app/state/user_guide_view";

/// What the window keeps in the tree: the page's key, and the shell opt-in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuideViewState {
    pub page: String,
    /// ⛔ **Off unless the person turned it on** (operator 12-21). A record without the key is off.
    pub shell: bool,
}

impl GuideViewState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(entity.data.as_slice()) else {
            return Self::default();
        };
        let field = |name: &str| value.as_map().and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(name))).map(|(_, v)| v);
        let page = field("page").and_then(|v| v.as_text()).unwrap_or("").to_string();
        let shell = field("shell").and_then(|v| v.as_bool()).unwrap_or(false);
        Self { page, shell }
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (entity_ecf::Value::Text("page".into()), entity_ecf::text(&self.page)),
            (entity_ecf::Value::Text("shell".into()), entity_ecf::Value::Bool(self.shell)),
        ]));
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

pub struct GuideWindow {
    window_id: WindowId,
    peer_id: String,
    watch: WindowWatch,
    /// The page — a working copy of `workspace/windows/{id}/state` (`D29`).
    state: Arc<Mutex<GuideViewState>>,
    /// Did [`Self::initialize`]'s synchronous read answer? (AP41)
    hydrated: Arc<AtomicBool>,
    /// The search box's text, for the results (exempt: a search is not kept).
    query: String,
    /// ⭐ **The top level a page below one was opened from**, for *Back* — one page, never a history (operator 12-21:
    /// *"it builds a whole stack of where you've ever clicked"*). It is what keeps 12-18's ruling: a topic opened from
    /// the results goes back to the results, not to Topics. This session's only — exempt like the search: after a
    /// reload, *Back* goes [`Page::up`].
    parent: Option<Page>,
    /// ⭐ **The page shown was reached by going DOWN from the one above it** — a guide from its topic (operator 12-22,
    /// the guide layer). *Back* then goes to that topic and keeps [`Self::parent`] for the topic's own *Back*.
    descended: bool,
}

impl GuideWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id,
            watch: WindowWatch::new(),
            state: Arc::new(Mutex::new(GuideViewState::default())),
            hydrated: Arc::new(AtomicBool::new(false)),
            query: String::new(),
            parent: None,
            descended: false,
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, peer_id, pm| {
                let mut window = GuideWindow::new(id, peer_id.to_string());
                // The cold read; `hydrate_durable` corrects it. This window is its state's only writer.
                window.initialize(pm);
                Box::new(window)
            },
        }
    }

    /// The page shown now.
    pub fn page(&self) -> Page {
        Page::from_key(&self.state.lock().unwrap().page)
    }

    /// Did the person turn the shell on?
    pub fn shell(&self) -> bool {
        self.state.lock().unwrap().shell
    }

    fn state_path(&self) -> String {
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    /// The cold synchronous read (AP41): authoritative on Direct, empty on Worker; the hydration job corrects it.
    fn initialize(&mut self, peers: &Peers) {
        let persisted = peers
            .get_entity(&self.peer_id, &self.state_path())
            .filter(|e| e.entity_type == STATE_TYPE)
            .map(|e| GuideViewState::from_entity(&e));
        self.hydrated.store(persisted.is_some(), Ordering::SeqCst);
        if let Some(state) = persisted {
            *self.state.lock().unwrap() = state;
        }
    }

    /// AP41's correction through the shared machinery. **Assign**: the page is all this window keeps.
    fn hydration_job(
        &self,
        peers: &Peers,
    ) -> Option<impl std::future::Future<Output = crate::shell::windowing::window::Hydration> + 'static> {
        let adopt = self.state.clone();
        let witness = self.state.clone();
        let current = self.state.clone();
        let watch = self.watch.flag();
        crate::shell::windowing::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(),
            STATE_TYPE,
            self.hydrated.clone(),
            move || witness.lock().unwrap().to_entity().data,
            move || current.lock().unwrap().to_entity(),
            move |e| {
                *adopt.lock().unwrap() = GuideViewState::from_entity(e);
                watch.mark();
            },
        )
    }

    /// Go to `page` from the one shown. A top level forgets where the person was; a page below one remembers the
    /// top level it was opened from, for *Back*.
    fn visit(&mut self, page: Page, peers: &Peers) -> bool {
        let from = self.page();
        if !self.go(page, peers) {
            return false;
        }
        // Down one level, from the page above: Back retraces it, and the branch's top level stays as it was.
        if !page.is_top() && !from.is_top() && page.up() == from {
            self.descended = true;
            return true;
        }
        self.descended = false;
        self.parent = if page.is_top() {
            None
        } else if from.is_top() {
            Some(from)
        } else {
            self.parent.or(Some(from.up()))
        };
        true
    }

    /// Show `page`, and keep it. `false` when it is the page already shown.
    fn go(&mut self, page: Page, peers: &Peers) -> bool {
        {
            let mut state = self.state.lock().unwrap();
            let key = page.key();
            if state.page == key {
                return false;
            }
            state.page = key;
        }
        self.keep(peers);
        true
    }

    /// Write the view state. The window's own, written over what is there (`B-178`); a press SETS it, so a
    /// re-applied press is the same act, and one made while the record is still being read is applied to it, never
    /// dropped (`rewrite_act`, `B-193`).
    fn keep(&self, peers: &Peers) {
        let state = self.state.lock().unwrap().clone();
        peers.rewrite_act(&self.peer_id, self.state_path(), move |_| Some(state.to_entity()));
    }

    #[cfg(test)]
    async fn hydrate_durable_for_test(&self, peers: &Peers) -> crate::shell::windowing::window::Hydration {
        match self.hydration_job(peers) {
            Some(job) => job.await,
            None => crate::shell::windowing::window::Hydration::AlreadyResolved,
        }
    }
}

impl WindowView for GuideWindow {
    fn title(&self) -> String {
        crate::i18n::window_title(TYPE_NAME)
    }

    fn type_name(&self) -> &'static str {
        TYPE_NAME
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// AP41 — correct `initialize`'s cold read. Called by `WindowManager::spawn` for every window.
    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        crate::shell::windowing::window_hydration::spawn_hydration(self.hydration_job(_peers));
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { event, value, .. } = action else { return };
        match event.as_str() {
            PAGE_EVENT => {
                if !self.visit(Page::from_key(value), peers) {
                    return;
                }
            }
            // ⭐ Up one level (operator 12-21), or to the top level this page was opened from; nothing from Topics.
            BACK_EVENT => {
                let to = if std::mem::take(&mut self.descended) {
                    self.page().up()
                } else {
                    self.parent.take().unwrap_or_else(|| self.page().up())
                };
                if !self.go(to, peers) {
                    return;
                }
            }
            SHELL_EVENT => {
                let on = value == "on";
                {
                    let mut state = self.state.lock().unwrap();
                    if state.shell == on {
                        return;
                    }
                    state.shell = on;
                }
                self.keep(peers);
            }
            // The box sits on every page's top row beside *Back* (operator 12-18: *"so you can jump right in"*):
            // typing in it from a topic or the glossary takes the person to the results.
            SEARCH_EVENT => {
                self.query = value.clone();
                if !self.query.trim().is_empty() {
                    self.visit(Page::Search, peers);
                }
            }
            // Enter (operator 12-18: *"I can't hit enter on it"*): to the results; on the results, the first one.
            SEARCH_ENTER_EVENT => {
                self.query = value.clone();
                if self.query.trim().is_empty() {
                    return;
                }
                let to = if self.page() == Page::Search {
                    match crate::shell::guide::search(&self.query, self.shell()).first() {
                        Some(hit) => hit.page,
                        None => return,
                    }
                } else {
                    Page::Search
                };
                self.visit(to, peers);
            }
            _ => return,
        }
        self.watch.mark_dirty();
    }

    /// Nothing in its render captures an element it later reads or writes: every control pushes an action.
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(&self, container: &web_sys::Element, _peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        crate::shell::dom::guide::render(container, ctx, self.page(), &self.query, self.shell());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(page: &str) -> Action {
        Action::WindowEvent { window_id: 1, event: PAGE_EVENT.into(), value: page.into() }
    }

    fn ev(event: &str, v: &str) -> Action {
        Action::WindowEvent { window_id: 1, event: event.into(), value: v.into() }
    }

    /// **`D29`**: the page a person was reading, and the shell opt-in, come back on the window that reopens at the
    /// same id.
    #[tokio::test]
    async fn the_page_and_the_shell_choice_survive_a_reopen() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = GuideWindow::new(1, pid.clone());
        assert_eq!(w.page(), Page::Topics, "the Guide opens on Topics (operator 12-21)");
        assert!(!w.shell(), "the shell is off until the person turns it on");
        w.handle_action(&go("topic/themes"), &peers);
        w.handle_action(&ev(SHELL_EVENT, "on"), &peers);
        assert_eq!(w.page(), Page::Topic(crate::shell::guide::topic("themes").unwrap()));
        drop(w);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut reopened = GuideWindow::new(1, pid.clone());
        reopened.initialize(&peers);
        assert_eq!(reopened.page().key(), "topic/themes", "the topic comes back");
        assert!(reopened.shell(), "and the shell stays on");

        reopened.handle_action(&go("help"), &peers);
        reopened.handle_action(&ev(SHELL_EVENT, "off"), &peers);
        drop(reopened);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let mut again = GuideWindow::new(1, pid);
        again.initialize(&peers);
        assert_eq!(again.page(), Page::Help, "a top level is kept too");
        assert!(!again.shell(), "and turning the shell off is kept");
    }

    /// A record from before 12-21 — no `shell` key, the home page's `""` — is Topics with the shell off.
    #[test]
    fn a_record_from_before_opens_on_topics_with_the_shell_off() {
        let old = Entity::new(
            STATE_TYPE,
            entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(entity_ecf::Value::Text("page".into()), entity_ecf::text(""))])),
        )
        .unwrap();
        let s = GuideViewState::from_entity(&old);
        assert!(!s.shell);
        assert_eq!(Page::from_key(&s.page), Page::Topics);
    }

    /// **AP42** — another window type's state at a reused id is not ours.
    #[tokio::test]
    async fn another_window_types_state_in_our_slot_is_refused() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let foreign = Entity::new(
            crate::shell::views::system_monitor::STATE_TYPE,
            GuideViewState { page: "glossary".into(), shell: true }.to_entity().data,
        )
        .expect("well-formed");
        peers.seed_write(&pid, crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1), foreign);
        let mut w = GuideWindow::new(1, pid);
        w.initialize(&peers);
        assert_eq!(w.page(), Page::Topics, "not ours, so not adopted");
        assert!(!w.shell());
        assert_eq!(w.hydrate_durable_for_test(&peers).await, crate::shell::windowing::window::Hydration::NonePersisted);
    }

    /// ⭐ **Back goes UP, never through a history** (operator 12-21: *"you'd think the back would just take you back
    /// to the … higher level menu … it builds a whole stack"*) — and a topic opened from the results still goes back
    /// to them (operator 12-18).
    #[test]
    fn back_goes_up_one_level_and_a_result_goes_back_to_the_results() {
        let peers = Peers::new_direct();
        let mut w = GuideWindow::new(1, peers.primary_peer_id().to_string());
        // Topic after topic after FAQ: one Back is Topics, not the topic before.
        w.handle_action(&go("topic/themes"), &peers);
        w.handle_action(&go("help"), &peers);
        w.handle_action(&go("topic/peers"), &peers);
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Help, "a topic opened from FAQ goes back to FAQ");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Topics, "FAQ goes up to Topics, not to the topic before it");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Topics, "Topics is the top: Back stays");
        w.handle_action(&go("glossary"), &peers);
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Topics, "the glossary is under Topics");

        // Search: Enter goes to the results, Enter there opens the first; Back is the results, then Topics.
        w.handle_action(&go("topic/themes"), &peers);
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "terminal"), &peers);
        assert_eq!(w.page(), Page::Search, "Enter from a topic goes to the results");
        let first = crate::shell::guide::search("terminal", false).first().map(|h| h.page).expect("a hit for `terminal`");
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "terminal"), &peers);
        assert_eq!(w.page(), first, "Enter on the results opens the first");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Search, "Back from a result is the results");
        assert_eq!(w.query, "terminal", "and they are still there");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Topics, "then up, not to the topic the search started on");
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "  "), &peers);
        assert_eq!(w.page(), Page::Topics, "Enter on a blank box moves nothing");

        // ⭐ The guide layer (operator 12-22): a guide goes back to its topic, then the topic to where it was opened.
        w.handle_action(&go("help"), &peers);
        w.handle_action(&go("topic/peers"), &peers);
        w.handle_action(&go("topic/peers/connect"), &peers);
        assert_eq!(w.page().key(), "topic/peers/connect");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page().key(), "topic/peers", "Back from a guide is its topic");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Help, "and the topic still goes back to where it was opened");
        // A guide opened from the results goes back to them.
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "rendezvous"), &peers);
        w.handle_action(&go("topic/peers/connect"), &peers);
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Search, "a guide opened from the results goes back to them");
    }

    #[test]
    fn the_codec_round_trips_and_typing_a_search_goes_to_the_results() {
        let s = GuideViewState { page: "topic/peers".into(), shell: true };
        assert_eq!(GuideViewState::from_entity(&s.to_entity()), s);
        let peers = Peers::new_direct();
        let mut w = GuideWindow::new(1, peers.primary_peer_id().to_string());
        w.handle_action(&ev(SEARCH_EVENT, " "), &peers);
        assert_eq!(w.page(), Page::Topics, "a blank box moves no page");
        w.handle_action(&go("glossary"), &peers);
        w.handle_action(&ev(SEARCH_EVENT, "theme"), &peers);
        assert_eq!(w.query, "theme");
        assert_eq!(w.page(), Page::Search, "typing in the top row's box from any page goes to the results");
    }
}
