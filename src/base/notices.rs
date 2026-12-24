//! **Every app-wide notice, classed** — the toolset model's §6 as data
//! (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES`, `B-389` item 5, Stage 0).
//!
//! A **fact** holds while it is true: no dismiss, gone when it stops holding. An
//! **event** happened once: it goes to the notification centre (or, when it answers
//! something the person just did, a toast) and is acknowledged there. Two
//! populations, never one list (§6.1).
//!
//! This table is what `B-392` (the notification centre) builds against. It records,
//! per banner id, the class, where the model puts it, and what the code does
//! **today** — so the distance between the two is a number that may only go down
//! ([`tests::every_notice_agrees_with_its_class`]).
//!
//! In-window notices (`files-notice`, `feed-notice`, …) stay local to their window
//! and are out of scope (§6.9); so are the static-export page's own ids.

// [`dismissible`] reads the class at run time (12-17 (n)); a row's placement, today's shape and `about` are read
// by its gates only, until `B-392`'s centre reads them. Remove this line in the commit that adds that reader.
#![cfg_attr(not(test), allow(dead_code))]

/// §6.1's two populations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeClass {
    /// Holds while true; no dismiss; gone when it stops holding.
    Fact,
    /// Happened once; acknowledged in the centre; retracts itself if it stops being true (§6.6).
    Event,
}

/// Where the model puts a notice (§6.2–§6.4; the placement of the three host facts ruled
/// by the operator 12-17 (i): only *this tab doesn't save* is a top banner; and 12-17 (o): a
/// standing fact is an entry in the notification centre, never a label on the top bar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// The top bar — only a fact that blocks work, or an event the person's own
    /// settings say should interrupt (§6.4).
    TopBanner,
    /// A quiet standing fact, listed in the notification centre while it holds: counted by nothing,
    /// never dismissed (§6.2: first arrival is quiet; ruled 12-17 (o): not on the top bar).
    Standing,
    /// The notification centre (§6.1).
    Centre,
    /// Answers something the person just did (§6.2: *action refused*).
    Toast,
}

/// One app-wide notice.
pub struct NoticeRow {
    /// The DOM id the code shows it under.
    pub id: &'static str,
    pub class: NoticeClass,
    pub belongs: Placement,
    /// Where the code shows it today.
    pub shown_today: Placement,
    /// What the code does today: can a person dismiss it?
    pub dismissible_today: bool,
    /// What it says, in one line, for a reader of this table.
    pub about: &'static str,
}

impl NoticeRow {
    /// Does today's shape obey the model? Shown where it belongs, and a fact never dismissible.
    pub fn agrees_with_its_class(&self) -> bool {
        self.shown_today == self.belongs && !(self.class == NoticeClass::Fact && self.dismissible_today)
    }
}

/// ⭐ **May the person dismiss the notice `id`?** Only an event (§6.1): a fact holds while true, and a
/// dismissed fact hides one that still holds. Derived from the class, so a banner cannot be given a
/// dismiss its class forbids. An id not in [`APP_NOTICES`] keeps one (the gate makes that id red anyway).
pub fn dismissible(id: &str) -> bool {
    APP_NOTICES.iter().find(|r| r.id == id).is_none_or(|r| r.class == NoticeClass::Event)
}

use NoticeClass::*;
use Placement::*;

/// Every app-wide notice id in `src/`. A new one is red until it is classed here.
pub const APP_NOTICES: &[NoticeRow] = &[
    NoticeRow { id: "backend-silent-banner", class: Fact, belongs: TopBanner, shown_today: TopBanner, dismissible_today: false,
        about: "the native peer (B) has gone silent" },
    NoticeRow { id: "device-auth-banner", class: Fact, belongs: Centre, shown_today: Centre, dismissible_today: false,
        about: "somebody connected and sees nothing yet — in the centre with Review, counted by the bell (operator 12-21)" },
    NoticeRow { id: "save-failing-banner", class: Fact, belongs: TopBanner, shown_today: TopBanner, dismissible_today: false,
        about: "saving is failing: writes are not reaching disk" },
    NoticeRow { id: "storage-banner", class: Fact, belongs: TopBanner, shown_today: TopBanner, dismissible_today: false,
        about: "this tab does not save (a second tab, memory only, or storage that failed to start) — §6.8" },
    NoticeRow { id: "evictable-fact", class: Fact, belongs: Standing, shown_today: Standing, dismissible_today: false,
        about: "saved, but the browser has not granted persistent storage: it may be cleared" },
    NoticeRow { id: "insecure-origin-fact", class: Fact, belongs: Standing, shown_today: Standing, dismissible_today: false,
        about: "this origin is not secure: no OPFS, camera or offline shell" },
    NoticeRow { id: "no-webrtc-fact", class: Fact, belongs: Standing, shown_today: Standing, dismissible_today: false,
        about: "this browser cannot make direct peer connections" },
    NoticeRow { id: "research-fact", class: Fact, belongs: Standing, shown_today: Standing, dismissible_today: false,
        about: "experimental research software: read the specs, test it, contribute (always)" },
    NoticeRow { id: "action-refused-toast", class: Event, belongs: Toast, shown_today: Toast, dismissible_today: true,
        about: "an action the person just took was refused" },
    NoticeRow { id: "update-event", class: Event, belongs: Centre, shown_today: Centre, dismissible_today: true,
        about: "a newer build is available" },
    NoticeRow { id: "watchdog-event", class: Event, belongs: Centre, shown_today: Centre, dismissible_today: true,
        about: "the page stalled" },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;


    /// Strings with a notice's suffix that name no element. `?watchdog-banner=1` is the query switch that opts
    /// into the stall event (`shell/app/start.rs`); it kept its name when the banner became `watchdog-event`
    /// (12-17 (o)), because a URL a person was told to type is not renamed under them.
    const NOT_NOTICES: &[&str] = &["watchdog-banner"];

    /// Every `"…-banner"`, `"…-fact"`, `"…-event"` and `"…-toast"` id the source shows, outside tests and the static-export
    /// page (whose ids belong to a published site, not this app).
    fn banner_ids_in_source() -> BTreeSet<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = BTreeSet::new();
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().is_some_and(|n| n == "tests") {
                        continue;
                    }
                    stack.push(p);
                    continue;
                }
                if p.extension().is_none_or(|x| x != "rs")
                    || p.ends_with("static_export.rs")
                    || p.ends_with("notices.rs")
                {
                    continue;
                }
                let src = std::fs::read_to_string(&p).unwrap();
                // Code before the test module only: a test's fixture is not a notice. (Not the
                // first `#[cfg(test)]`: a test-only item above the code would cut real ids.)
                let src = src.split("#[cfg(test)]\nmod ").next().unwrap_or("");
                for suffix in ["-banner", "-fact", "-event", "-toast"] {
                    let needle = format!("{suffix}\"");
                    let mut rest = src;
                    while let Some(i) = rest.find(&needle) {
                        let head = &rest[..i];
                        if let Some(q) = head.rfind('"') {
                            let id = &head[q + 1..];
                            // `"data-fact"` is an attribute's name, not a notice.
                            if !id.is_empty()
                                && id != "data"
                                && !NOT_NOTICES.contains(&format!("{id}{suffix}").as_str())
                                && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                            {
                                out.insert(format!("{id}{suffix}"));
                            }
                        }
                        rest = &rest[i + 1..];
                    }
                }
            }
        }
        out
    }

    /// `B-389` item 5: every banner id in the source is classed, and no class names
    /// an id the source no longer shows.
    #[test]
    fn every_app_wide_notice_is_classed_fact_or_event() {
        let shown = banner_ids_in_source();
        let classed: BTreeSet<String> = APP_NOTICES.iter().map(|r| r.id.to_string()).collect();
        let unclassed: Vec<_> = shown.difference(&classed).collect();
        let stale: Vec<_> = classed.difference(&shown).collect();
        assert!(unclassed.is_empty(), "notices with no class in base::notices::APP_NOTICES: {unclassed:?}");
        assert!(stale.is_empty(), "classed notices the source no longer shows: {stale:?}");
    }

    /// A fact is never dismissible, by the class — the runtime reads [`dismissible`], so this pins it.
    #[test]
    fn a_fact_is_never_dismissible_and_an_event_is() {
        for r in APP_NOTICES {
            assert_eq!(dismissible(r.id), r.class == Event, "`{}`", r.id);
            if r.class == Fact {
                assert!(!r.dismissible_today, "`{}` is a fact and says it is dismissible today", r.id);
            }
        }
        assert!(!dismissible("storage-banner"), "this tab doesn't save: no dismiss (ruled 12-17 (i))");
    }

    /// Every notice is where §6 puts it, and no fact is dismissible. Was a ratchet that `B-392` lowered 6 → 3 → 0
    /// (12-17 (i)–(o)); at 0 it is the rule a new notice must meet — class it, then show it where its class says.
    #[test]
    fn every_notice_agrees_with_its_class() {
        let disagreeing: Vec<&str> =
            APP_NOTICES.iter().filter(|r| !r.agrees_with_its_class()).map(|r| r.id).collect();
        assert!(disagreeing.is_empty(), "notices shown other than where their class puts them: {disagreeing:?}");
    }
}
