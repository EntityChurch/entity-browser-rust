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
//! ([`tests::notices_that_disagree_with_their_class_only_go_down`]).
//!
//! In-window notices (`files-notice`, `feed-notice`, …) stay local to their window
//! and are out of scope (§6.9); so are the static-export page's own ids.

// ⛔ Read by its two gates only, until `B-392`'s notification centre reads it at run time (a
// reader now would change banner behaviour the model's §6 amendment still waits on). Remove
// this line in the commit that adds that reader.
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
/// by the operator 12-17 (i): only *this tab doesn't save* is a top banner).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// The top bar — only a fact that blocks work, or an event the person's own
    /// settings say should interrupt (§6.4).
    TopBanner,
    /// A quiet standing fact: shown while it holds, counted by nothing (§6.2: first arrival is quiet).
    Indicator,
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
    /// What the code does today: a top banner a person can dismiss?
    pub dismissible_today: bool,
    /// What it says, in one line, for a reader of this table.
    pub about: &'static str,
}

impl NoticeRow {
    /// Does today's shape obey the class? A fact must not be dismissible; an event
    /// must not sit in the top bar (today every app-wide notice is a top banner).
    pub fn agrees_with_its_class(&self) -> bool {
        match self.class {
            NoticeClass::Fact => !self.dismissible_today,
            NoticeClass::Event => false,
        }
    }
}

use NoticeClass::*;
use Placement::*;

/// Every app-wide notice id in `src/`. A new one is red until it is classed here.
pub const APP_NOTICES: &[NoticeRow] = &[
    NoticeRow { id: "backend-silent-banner", class: Fact, belongs: TopBanner, dismissible_today: false,
        about: "the native peer (B) has gone silent" },
    NoticeRow { id: "device-auth-banner", class: Fact, belongs: TopBanner, dismissible_today: false,
        about: "a device is waiting to be authorized" },
    NoticeRow { id: "save-failing-banner", class: Fact, belongs: TopBanner, dismissible_today: false,
        about: "saving is failing: writes are not reaching disk" },
    NoticeRow { id: "storage-banner", class: Fact, belongs: TopBanner, dismissible_today: true,
        about: "this tab does not save (a second tab, or storage the browser may evict) — §6.8" },
    NoticeRow { id: "insecure-origin-banner", class: Fact, belongs: Indicator, dismissible_today: true,
        about: "this origin is not secure: no OPFS, camera or offline shell" },
    NoticeRow { id: "no-webrtc-banner", class: Fact, belongs: Indicator, dismissible_today: true,
        about: "this browser cannot make direct peer connections" },
    NoticeRow { id: "create-refused-banner", class: Event, belongs: Toast, dismissible_today: true,
        about: "an action the person just took was refused" },
    NoticeRow { id: "update-banner", class: Event, belongs: Centre, dismissible_today: true,
        about: "a newer build is available" },
    NoticeRow { id: "watchdog-banner", class: Event, belongs: Centre, dismissible_today: true,
        about: "the page stalled" },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// How many rows still disagree with their class. ⛔ **Only goes down**: lower it in
    /// the commit that moves a notice to its place (`B-392`).
    const DISAGREEING_CEILING: usize = 6;

    /// Every `"…-banner"` id the source shows, outside tests and the static-export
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
                let mut rest = src;
                while let Some(i) = rest.find("-banner\"") {
                    let head = &rest[..i];
                    if let Some(q) = head.rfind('"') {
                        let id = &head[q + 1..];
                        if !id.is_empty()
                            && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                        {
                            out.insert(format!("{id}-banner"));
                        }
                    }
                    rest = &rest[i + 1..];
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

    /// The ratchet `B-392` lowers: a dismissible fact, or an event in the top bar.
    #[test]
    fn notices_that_disagree_with_their_class_only_go_down() {
        let disagreeing: Vec<&str> =
            APP_NOTICES.iter().filter(|r| !r.agrees_with_its_class()).map(|r| r.id).collect();
        assert!(
            disagreeing.len() <= DISAGREEING_CEILING,
            "{} notices disagree with their class (ceiling {DISAGREEING_CEILING}): {disagreeing:?}",
            disagreeing.len()
        );
    }
}
