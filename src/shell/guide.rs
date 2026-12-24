//! ⭐ **The User Guide's pages, as data** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5, `B-391`).
//!
//! The operator, 12-17: *"anyone who's there, I don't know what to do, they click the User Guide button and it sets
//! them off … the entry point to the discovery of the system."* And: *"the user guide will be composed from the tool
//! set that a power user would use."* So:
//!
//! - **Three ways in**: Topics · Glossary · Search ([`Page`]).
//! - **A topic** is the operator's own sections (12-17: apps · themes · peers · sharing and the network · developer
//!   and publishing · hosting your own · system and settings), plus *getting around*, the short tour.
//! - **A task card is a list of steps**, and a step that can be done for the person **names a command** — a shell
//!   line, run through the palette's own road (`Action::PaletteRun`), never a closure the Guide holds (§5, research
//!   §7e). ⛔ This first slice offers only **navigate** commands, which a Guide step may run unasked (§4's effect
//!   class): opening a window. A step that would change something is text until it can name its command and ask
//!   (`every_step_command_is_a_complete_navigate_line`).
//! - **The reference is derived**: each topic names the windows it is about, and each window's line is the one the
//!   menu and the palette already show (`i18n::window_description`) — never a second description.
//!
//! Every word is an i18n key (`guide.*`), so the pages are data a translation reaches. ◻ Pages a deployment or an
//! app contributes (§5) and the same pages rendered as a published site are later slices; this table is their shape.

/// The icon a way in or a topic shows (drawn by `dom::icons::guide_icon`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Topics,
    Glossary,
    Search,
    Start,
    Apps,
    Themes,
    Peers,
    Sharing,
    Making,
    Hosting,
    System,
}

/// One step of a task: what to do, and the command that does it for the person when there is one.
#[derive(Debug)]
pub struct Step {
    /// i18n key of the sentence.
    pub text: &'static str,
    /// ⭐ **A control the sentence names, by the control's own key** — `("theme", "settings.theme")` fills
    /// `{theme}`. So the Guide says what the button says in every language, and a renamed button renames the step.
    pub names: &'static [(&'static str, &'static str)],
    /// A complete **navigate** command line (`open Settings`), or `None` for a step only the person can take.
    pub does: Option<&'static str>,
}

impl Step {
    /// The sentence in the person's language, with each named control's own label in its slot.
    pub fn sentence(&self) -> String {
        let labels: Vec<(&str, String)> = self.names.iter().map(|(slot, key)| (*slot, crate::i18n::t(key, &[]))).collect();
        let args: Vec<(&str, &str)> = labels.iter().map(|(s, v)| (*s, v.as_str())).collect();
        crate::i18n::t(self.text, &args)
    }
}

/// A task card: a title and its steps (Diátaxis's *how-to*).
#[derive(Debug)]
pub struct Task {
    /// i18n key.
    pub title: &'static str,
    pub steps: &'static [Step],
}

/// One topic: an area of the app, its task cards and the windows it is about.
#[derive(Debug)]
pub struct Topic {
    /// Stable id — what a page key and a link name.
    pub id: &'static str,
    pub icon: Icon,
    /// i18n keys.
    pub title: &'static str,
    pub intro: &'static str,
    pub tasks: &'static [Task],
    /// Window type names (the registry's identity keys); their lines come from the window catalog.
    pub windows: &'static [&'static str],
}

/// One glossary entry: i18n keys of the word and what it means.
#[derive(Debug)]
pub struct Term {
    pub word: &'static str,
    pub means: &'static str,
}

const fn say(text: &'static str) -> Step {
    Step { text, names: &[], does: None }
}

const fn run(text: &'static str, line: &'static str) -> Step {
    Step { text, names: &[], does: Some(line) }
}

const fn run_naming(text: &'static str, names: &'static [(&'static str, &'static str)], line: &'static str) -> Step {
    Step { text, names, does: Some(line) }
}

/// The topics, in the order the Topics page shows them: the tour first, then what most people come for.
pub const TOPICS: &[Topic] = &[
    Topic {
        id: "start",
        icon: Icon::Start,
        title: "guide.topic.start",
        intro: "guide.topic.start.intro",
        tasks: &[
            Task { title: "guide.task.open_window", steps: &[say("guide.step.open_window")] },
            Task { title: "guide.task.palette", steps: &[say("guide.step.palette")] },
            Task { title: "guide.task.notices", steps: &[say("guide.step.notices")] },
            Task { title: "guide.task.keys", steps: &[run_naming("guide.step.keys", &[("keybinds", "window.keybinds")], "open Keybinds")] },
        ],
        windows: &["User Guide", "Notifications", "Keybinds"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "apps",
        icon: Icon::Apps,
        title: "guide.topic.apps",
        intro: "guide.topic.apps.intro",
        tasks: &[
            Task { title: "guide.task.run_app", steps: &[run("guide.step.run_app", "open Apps")] },
            Task { title: "guide.task.read_site", steps: &[run("guide.step.read_site", "open Site Browser")] },
            Task {
                title: "guide.task.chat",
                steps: &[
                    run("guide.step.chat.connect", "open Peer Connections"),
                    run("guide.step.chat.start", "open Chat"),
                ],
            },
            Task { title: "guide.task.follow", steps: &[run_naming("guide.step.follow", &[("follow", "feed.follow"), ("post", "feed.compose.post")], "open Feed")] },
        ],
        windows: &["Apps", "Programs", "Chat", "Feed", "Site Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "themes",
        icon: Icon::Themes,
        title: "guide.topic.themes",
        intro: "guide.topic.themes.intro",
        tasks: &[
            Task { title: "guide.task.change_theme", steps: &[run_naming(
                    "guide.step.change_theme",
                    &[("appearance", "settings.appearance"), ("theme", "settings.theme")],
                    "open Settings",
                )] },
            Task { title: "guide.task.make_theme", steps: &[run("guide.step.make_theme", "open Theme Editor")] },
        ],
        windows: &["Settings", "Theme Editor"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "peers",
        icon: Icon::Peers,
        title: "guide.topic.peers",
        intro: "guide.topic.peers.intro",
        tasks: &[
            Task { title: "guide.task.meet", steps: &[run("guide.step.meet", "open Peer Connections")] },
            Task { title: "guide.task.add_peer", steps: &[run_naming("guide.step.add_peer", &[("add", "peers.add_a_peer")], "open Peers")] },
            Task { title: "guide.task.identities", steps: &[run("guide.step.identities", "open Key Manager")] },
        ],
        windows: &["Peer Connections", "Peers", "Key Manager"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "sharing",
        icon: Icon::Sharing,
        title: "guide.topic.sharing",
        intro: "guide.topic.sharing.intro",
        tasks: &[
            Task { title: "guide.task.share_folder", steps: &[run_naming("guide.step.share_folder", &[("share", "files.share_with")], "open Files")] },
            Task { title: "guide.task.who_sees", steps: &[run("guide.step.who_sees", "open Sharing")] },
            Task { title: "guide.task.get_file", steps: &[run("guide.step.get_file", "open File Transfer")] },
        ],
        windows: &["Files", "File Transfer", "Sharing", "Registry Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "making",
        icon: Icon::Making,
        title: "guide.topic.making",
        intro: "guide.topic.making.intro",
        tasks: &[
            Task { title: "guide.task.make_site", steps: &[run("guide.step.make_site", "open Site Creator")] },
            Task { title: "guide.task.shell", steps: &[run("guide.step.shell", "open Shell")] },
        ],
        windows: &[
            "Site Creator", // i18n-ignore — window identity key
            "Repositories", // i18n-ignore — window identity key
            "Builds",
            "Shell",
            "Entity Tree", // i18n-ignore — window identity key
            "Execute Console", // i18n-ignore — window identity key
            "Query Console", // i18n-ignore — window identity key
            "Event Log", // i18n-ignore — window identity key
            "Chain Trace", // i18n-ignore — window identity key
            "Path Tap", // i18n-ignore — window identity key
            "Wire Recorder", // i18n-ignore — window identity key
            "Content Stream", // i18n-ignore — window identity key
        ],
    },
    Topic {
        id: "hosting",
        icon: Icon::Hosting,
        title: "guide.topic.hosting",
        intro: "guide.topic.hosting.intro",
        tasks: &[
            Task { title: "guide.task.native_peer", steps: &[run("guide.step.native_peer", "open System Overview")] },
            Task { title: "guide.task.terminal", steps: &[run("guide.step.terminal", "open Terminal")] },
        ],
        windows: &["System Overview", "Terminal"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "system",
        icon: Icon::System,
        title: "guide.topic.system",
        intro: "guide.topic.system.intro",
        tasks: &[
            Task { title: "guide.task.preferences", steps: &[run("guide.step.preferences", "open Settings")] },
            Task { title: "guide.task.space", steps: &[run("guide.step.space", "open Storage")] },
        ],
        windows: &["Settings", "Storage", "System Monitor", "Access Log"], // i18n-ignore — window identity keys
    },
];

/// The glossary, in no order: the page sorts by the translated word.
pub const GLOSSARY: &[Term] = &[
    Term { word: "guide.term.peer", means: "guide.term.peer.means" },
    Term { word: "guide.term.native_peer", means: "guide.term.native_peer.means" },
    Term { word: "guide.term.tree", means: "guide.term.tree.means" },
    Term { word: "guide.term.window", means: "guide.term.window.means" },
    Term { word: "guide.term.permission", means: "guide.term.permission.means" },
    Term { word: "guide.term.site", means: "guide.term.site.means" },
    Term { word: "guide.term.publish", means: "guide.term.publish.means" },
    Term { word: "guide.term.feed", means: "guide.term.feed.means" },
    Term { word: "guide.term.registry", means: "guide.term.registry.means" },
    Term { word: "guide.term.command", means: "guide.term.command.means" },
    Term { word: "guide.term.palette", means: "guide.term.palette.means" },
    Term { word: "guide.term.theme", means: "guide.term.theme.means" },
];

/// Which page the Guide shows. Its key is what the window keeps in the tree, so a reload comes back to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    /// The three ways in.
    #[default]
    Home,
    Topics,
    Topic(&'static Topic),
    Glossary,
    Search,
}

impl PartialEq for Topic {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for Topic {}

impl Page {
    /// The page's key: `""`, `topics`, `topic/{id}`, `glossary`, `search`.
    pub fn key(self) -> String {
        match self {
            Page::Home => String::new(),
            Page::Topics => "topics".into(),
            Page::Topic(t) => format!("topic/{}", t.id),
            Page::Glossary => "glossary".into(),
            Page::Search => "search".into(),
        }
    }

    /// Back from a key. ⚠ **An unknown key is the home page** — a key a newer build wrote, or a topic since
    /// removed, lands somewhere real.
    pub fn from_key(key: &str) -> Page {
        match key {
            "topics" => Page::Topics,
            "glossary" => Page::Glossary,
            "search" => Page::Search,
            k => k.strip_prefix("topic/").and_then(topic).map_or(Page::Home, Page::Topic),
        }
    }

    /// Where *back* goes: a topic to the topics, everything else home.
    pub fn up(self) -> Page {
        match self {
            Page::Topic(_) => Page::Topics,
            _ => Page::Home,
        }
    }
}

/// The topic `id`.
pub fn topic(id: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|t| t.id == id)
}

/// A step's button label: `open X` is *Open X*, in the person's language, by X's own title.
pub fn step_label(line: &str) -> String {
    match line.strip_prefix("open ") {
        Some(name) => crate::i18n::t("guide.open_window", &[("window", &crate::i18n::window_title(name))]),
        None => line.to_string(),
    }
}

/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Where pressing it goes.
    pub page: Page,
    /// The heading shown — a topic's title, a task's, a word, a window's.
    pub title: String,
    /// The line under it.
    pub line: String,
}

/// **Search the whole Guide** in the person's language — topic titles and intros, task titles and steps, the
/// glossary, and the windows each topic names (their catalog line). Case-insensitive, every word of the query must
/// appear. A task or a window leads to its topic; a word to the glossary. Empty query: nothing.
pub fn search(query: &str) -> Vec<Hit> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let matches = |hay: &str| {
        let hay = hay.to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    };
    let t = |k: &str| crate::i18n::t(k, &[]);
    let mut out = Vec::new();
    for topic in TOPICS {
        let (title, intro) = (t(topic.title), t(topic.intro));
        if matches(&format!("{title} {intro}")) {
            out.push(Hit { page: Page::Topic(topic), title: title.clone(), line: intro.clone() });
        }
        for task in topic.tasks {
            let head = t(task.title);
            let body: Vec<String> = task.steps.iter().map(Step::sentence).collect();
            if matches(&format!("{head} {}", body.join(" "))) {
                out.push(Hit { page: Page::Topic(topic), title: head, line: title.clone() });
            }
        }
        for name in topic.windows {
            let (wt, about) = (crate::i18n::window_title(name), crate::i18n::window_description(name).unwrap_or_default());
            if matches(&format!("{wt} {about}")) {
                out.push(Hit { page: Page::Topic(topic), title: wt, line: about });
            }
        }
    }
    for term in GLOSSARY {
        let (word, means) = (t(term.word), t(term.means));
        if matches(&format!("{word} {means}")) {
            out.push(Hit { page: Page::Glossary, title: word, line: means });
        }
    }
    // A window two topics name is one result, under the first.
    let mut seen = std::collections::HashSet::new();
    out.retain(|h| seen.insert((h.title.clone(), h.line.clone())));
    out
}

/// The glossary in the person's language, sorted by the word as they read it.
pub fn glossary() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> =
        GLOSSARY.iter().map(|g| (crate::i18n::t(g.word, &[]), crate::i18n::t(g.means, &[]))).collect();
    v.sort_by_key(|(w, _)| w.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::command_palette::classify;
    use entity_shell::Effect;

    fn keys() -> Vec<&'static str> {
        let mut k = Vec::new();
        for topic in TOPICS {
            k.extend([topic.title, topic.intro]);
            for task in topic.tasks {
                k.push(task.title);
                k.extend(task.steps.iter().map(|s| s.text));
                k.extend(task.steps.iter().flat_map(|s| s.names.iter().map(|(_, key)| *key)));
            }
        }
        for g in GLOSSARY {
            k.extend([g.word, g.means]);
        }
        k
    }

    /// Every word on a page is in the catalog: a missing key would show the key itself to a person.
    #[test]
    fn every_guide_key_has_english_text() {
        let have: std::collections::HashSet<&str> = crate::i18n::en_keys_with_prefix("").into_iter().collect();
        let missing: Vec<&str> = keys().into_iter().filter(|k| !have.contains(k)).collect();
        assert!(missing.is_empty(), "guide keys with no English text: {missing:?}");
    }

    /// ⭐ **A step that does something names a command the registry knows, complete, and *navigate*** (§5: *offer
    /// to do it, by naming a command*; §4: a navigate command may run unasked). And an `open` names a window that
    /// exists. A step that needs a command we lack is a missing command, found — it is text until the command
    /// exists, never a closure in the Guide.
    #[test]
    fn every_step_command_is_a_complete_navigate_line() {
        let registry = crate::shell::views::shell::model::registry();
        for topic in TOPICS {
            for task in topic.tasks {
                for line in task.steps.iter().filter_map(|s| s.does) {
                    let typed = classify(&registry, line).unwrap_or_else(|| panic!("{line}: no such command"));
                    assert_eq!(typed.effect, Effect::Navigate, "{line}: a Guide step may only navigate unasked");
                    assert!(typed.complete, "{line}: a required parameter is missing");
                    assert!(typed.available, "{line}: the palette's road cannot run it");
                    if let Some(name) = line.strip_prefix("open ") {
                        assert_eq!(
                            crate::shell::views::shell::model::resolve_window_name(name),
                            Some(name),
                            "{line}: not a window's exact name"
                        );
                    }
                }
            }
        }
    }

    /// ⭐ **Every window the menu offers lives in some topic** — so a new window is red until the Guide says where
    /// a person meets it (AP77: the population is the registry's, never recalled). And every window a topic names
    /// is registered.
    #[test]
    fn every_offered_window_is_in_a_topic_and_every_named_one_exists() {
        let named: std::collections::HashSet<&str> = TOPICS.iter().flat_map(|t| t.windows.iter().copied()).collect();
        let offered: Vec<&str> = crate::shell::windowing::window_registry::window_groups()
            .into_iter()
            .flat_map(|(_, names)| names)
            .collect();
        let missing: Vec<&&str> = offered.iter().filter(|n| !named.contains(**n)).collect();
        assert!(missing.is_empty(), "windows the menu offers that no Guide topic names: {missing:?}");
        let registered = crate::shell::views::shell::model::window_types();
        for n in &named {
            assert!(registered.contains(n), "a Guide topic names {n:?}, which is not a registered window");
        }
    }

    #[test]
    fn topic_ids_are_unique_and_a_page_key_round_trips() {
        let mut ids = std::collections::HashSet::new();
        for t in TOPICS {
            assert!(ids.insert(t.id), "duplicate topic id {}", t.id);
            assert_eq!(Page::from_key(&Page::Topic(t).key()), Page::Topic(t));
        }
        for p in [Page::Home, Page::Topics, Page::Glossary, Page::Search] {
            assert_eq!(Page::from_key(&p.key()), p);
        }
        assert_eq!(Page::from_key("topic/gone"), Page::Home, "a removed topic lands home");
        assert_eq!(Page::from_key("from-a-newer-build"), Page::Home);
    }

    #[test]
    fn search_finds_a_task_a_window_and_a_word_and_nothing_for_nothing() {
        assert!(search("   ").is_empty());
        let hits = search("theme");
        assert!(hits.iter().any(|h| h.page == Page::Topic(topic("themes").unwrap())), "{hits:?}");
        assert!(hits.iter().any(|h| h.page == Page::Glossary), "the glossary's *Theme*: {hits:?}");
        let hits = search("terminal");
        assert!(hits.iter().any(|h| h.page == Page::Topic(topic("hosting").unwrap())), "{hits:?}");
        assert!(search("zzqx-nothing").is_empty());
    }

    /// A step that names a control fills every slot: no `{theme}` reaches a person.
    #[test]
    fn a_step_naming_a_control_says_its_label() {
        for topic in TOPICS {
            for task in topic.tasks {
                for step in task.steps {
                    let said = step.sentence();
                    assert!(!said.contains('{'), "{}: an unfilled slot in {said:?}", step.text);
                }
            }
        }
        let theme = TOPICS.iter().flat_map(|t| t.tasks).flat_map(|t| t.steps).find(|s| s.text == "guide.step.change_theme");
        assert!(theme.unwrap().sentence().contains(&crate::i18n::t("settings.appearance", &[])));
    }

    #[test]
    fn a_step_label_is_the_window_title() {
        // The slot's value is bidi-isolated by `i18n::t` (right in an RTL sentence); the words are what count.
        assert_eq!(step_label("open Theme Editor").replace(['\u{2068}', '\u{2069}'], ""), "Open Theme Editor");
    }
}
