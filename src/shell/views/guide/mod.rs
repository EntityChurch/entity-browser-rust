//! ⭐ **The User Guide window** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5, `B-391`) — opened from the top
//! bar's *User Guide* button, beside the bell (ruled 12-17 (o)), and from the menu and the palette like any window.
//!
//! The pages are data (`crate::shell::guide`); this window only keeps **which page is open** and what is typed in
//! its search box. A step's *Open …* button pushes the palette's own road (`Action::PaletteRun`) from the DOM, so
//! the Guide runs commands without holding one.
//!
//! **One durable fact: the page** ([`GuideViewState`], `D29`) — a reload comes back to the topic a person was
//! reading. The search text is the box's draft, kept for this session only: what a person typed into a search is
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
/// *Back*: the page the person came from.
pub const BACK_EVENT: &str = "guide_back";
/// The search box's draft id.
pub const SEARCH_FIELD: &str = "guide-search";

/// Entity type of this window's view-state — the discriminator that keeps another window's state, left at a
/// reused window id, out (AP42).
pub const STATE_TYPE: &str = "app/state/user_guide_view";

/// What the window keeps in the tree: the page's key.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuideViewState {
    pub page: String,
}

impl GuideViewState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(entity.data.as_slice()) else {
            return Self::default();
        };
        let page = value
            .as_map()
            .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("page")))
            .and_then(|(_, v)| v.as_text())
            .unwrap_or("")
            .to_string();
        Self { page }
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("page".into()),
            entity_ecf::text(&self.page),
        )]));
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
    /// The pages the person came through, for *Back* (operator 12-18: back from a search result must return to
    /// the results, not to the topic list). This session's only — exempt like the search: what a reload brings
    /// back is the page, and *Back* from there goes up.
    history: Vec<Page>,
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
            history: Vec::new(),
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

    /// Go to `page` from the one shown, remembering it for *Back*.
    fn visit(&mut self, page: Page, peers: &Peers) -> bool {
        let from = self.page();
        if !self.go(page, peers) {
            return false;
        }
        self.history.push(from);
        true
    }

    /// Show `page`, and keep it. `false` when it is the page already shown.
    fn go(&mut self, page: Page, peers: &Peers) -> bool {
        let page = page.key();
        {
            let mut state = self.state.lock().unwrap();
            if state.page == page {
                return false;
            }
            state.page = page.clone();
        }
        // The window's own view state, written over what is there (`B-178`); a press SETS the page, so a re-applied
        // press is the same act, and one made while the record is still being read is applied to it, never dropped
        // (`rewrite_act`, `B-193`).
        peers.rewrite_act(&self.peer_id, self.state_path(), move |_| Some(GuideViewState { page: page.clone() }.to_entity()));
        true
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
            BACK_EVENT => {
                let to = self.history.pop().unwrap_or_else(|| self.page().up());
                if !self.go(to, peers) {
                    return;
                }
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
                    match crate::shell::guide::search(&self.query).first() {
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
        crate::shell::dom::guide::render(container, ctx, self.page(), &self.query);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(page: &str) -> Action {
        Action::WindowEvent { window_id: 1, event: PAGE_EVENT.into(), value: page.into() }
    }

    /// **`D29`**: the page a person was reading comes back on the window that reopens at the same id.
    #[tokio::test]
    async fn the_page_survives_a_reopen() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = GuideWindow::new(1, pid.clone());
        w.handle_action(&go("topic/themes"), &peers);
        assert_eq!(w.page(), Page::Topic(crate::shell::guide::topic("themes").unwrap()));
        drop(w);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut reopened = GuideWindow::new(1, pid.clone());
        reopened.initialize(&peers);
        assert_eq!(reopened.page().key(), "topic/themes", "the topic comes back");

        reopened.handle_action(&go(""), &peers);
        drop(reopened);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let mut again = GuideWindow::new(1, pid);
        again.initialize(&peers);
        assert_eq!(again.page(), Page::Home, "and going home is kept too");
    }

    /// **AP42** — another window type's state at a reused id is not ours.
    #[tokio::test]
    async fn another_window_types_state_in_our_slot_is_refused() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let foreign = Entity::new(
            crate::shell::views::system_monitor::STATE_TYPE,
            GuideViewState { page: "glossary".into() }.to_entity().data,
        )
        .expect("well-formed");
        peers.seed_write(&pid, crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1), foreign);
        let mut w = GuideWindow::new(1, pid);
        w.initialize(&peers);
        assert_eq!(w.page(), Page::Home, "not ours, so not adopted");
        assert_eq!(w.hydrate_durable_for_test(&peers).await, crate::shell::windowing::window::Hydration::NonePersisted);
    }

    /// **Back returns where the person came from, and Enter searches** (operator 12-18: *"I can't hit enter on it
    /// … you have to go and retype to get it to repopulate"*).
    #[test]
    fn back_returns_to_the_results_and_enter_opens_the_first_hit() {
        let peers = Peers::new_direct();
        let mut w = GuideWindow::new(1, peers.primary_peer_id().to_string());
        let ev = |event: &str, v: &str| Action::WindowEvent { window_id: 1, event: event.into(), value: v.into() };
        w.handle_action(&go("glossary"), &peers);
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "terminal"), &peers);
        assert_eq!(w.page(), Page::Search, "Enter from the glossary goes to the results");
        let first = crate::shell::guide::search("terminal").first().map(|h| h.page).expect("a hit for `terminal`");
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "terminal"), &peers);
        assert_eq!(w.page(), first, "Enter on the results opens the first");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Search, "Back from a result is the results, not the topic list");
        assert_eq!(w.query, "terminal", "and they are still there");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Glossary, "then where the search started");
        w.handle_action(&ev(BACK_EVENT, ""), &peers);
        assert_eq!(w.page(), Page::Home, "with no history left, Back goes up");
        w.handle_action(&ev(SEARCH_ENTER_EVENT, "  "), &peers);
        assert_eq!(w.page(), Page::Home, "Enter on a blank box moves nothing");
    }

    #[test]
    fn the_codec_round_trips_and_typing_a_search_goes_to_the_results() {
        let s = GuideViewState { page: "topic/peers".into() };
        assert_eq!(GuideViewState::from_entity(&s.to_entity()), s);
        let peers = Peers::new_direct();
        let mut w = GuideWindow::new(1, peers.primary_peer_id().to_string());
        let search = |v: &str| Action::WindowEvent { window_id: 1, event: SEARCH_EVENT.into(), value: v.into() };
        w.handle_action(&search(" "), &peers);
        assert_eq!(w.page(), Page::Home, "a blank box moves no page");
        w.handle_action(&go("glossary"), &peers);
        w.handle_action(&search("theme"), &peers);
        assert_eq!(w.query, "theme");
        assert_eq!(w.page(), Page::Search, "typing in the top row's box from any page goes to the results");
    }
}
