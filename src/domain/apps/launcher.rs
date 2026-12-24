//! **What the launcher shows, read off either shape** — `B-62` increment 6b,
//! second half, and the first step in this arc a person can see.
//!
//! [`crate::domain::apps::view`] reads *one app a person already picked*. This module
//! answers the question in front of it: **which apps are there at all**, over a
//! profile that may hold the deployed `app/app-catalog` per set
//! ([`crate::domain::apps::format`]), §2.4's one catalog per publisher
//! ([`crate::domain::apps::catalog`]), or — for the whole of the cutover — **both**.
//!
//! ⚠ Deliberately pure and native-gated: no DOM, no fetch, no spawn. The window
//! sequences it (`crate::shell::views::games`); every decision about *what the list is*
//! is here, where `make test` reaches it.
//!
//! ## ⭐ One list, and the new shape wins where both describe the same app
//!
//! A returning profile mid-cutover holds the old catalog **and** the new one:
//! nothing we run moves entities already in somebody's browser, so the legacy
//! copy is still there after the publisher flips. Both would list `calculator`.
//! It appears **once**, from §2.4, because the release is the authoritative
//! thing (R3) and the display copies beside it are advisory. The suppressed one
//! is recorded as a [`LauncherNote::Shadowed`] rather than dropped silently.
//!
//! ⛔ **And once a publisher's §2.4 catalog is held, none of its per-set list
//! fetched from its origin shows** (`B-281`): an id only the old list names is
//! one the publisher dropped, recorded as [`LauncherNote::Withdrawn`]. A
//! publisher with no §2.4 catalog, and this profile's own tree, keep the dual read.
//!
//! ## ⛔⛔ The set is NOT expressible in the §2 shape — and it is load-bearing twice
//!
//! §8's migration table has a row *"sets `games`/`apps` as path segments"* whose
//! right-hand column is **empty**, and nothing noticed until a reader needed it:
//!
//! - the publisher's `type` (`canvas-game` · `tool` · `calendar`) is what
//!   [`crate::domain::apps::paths::set_for_type`] splits on, and §8 sends `type` to
//!   `category` **(presentation)** + `payload_kind` **(runtime)**. The mint
//!   leaves `category` as the publisher's own word (`puzzle`, `audio`, …) and
//!   sends `type` to `payload_kind` alone — where `canvas-game` and `tool` are
//!   the **same value**, `web-document`. ⇒ a minted release cannot say *this is
//!   a game*;
//! - and the set decides two live things: the **Games chip**
//!   (`category::coarse_for` — *"set wins over category, deliberately"*) and
//!   **every path a person's own state hangs off** (the save, the backups, the
//!   workspace prefix, the window's size key).
//!
//! **Measured** at `entity-apps` `d263c2f9`, 55 entries: `type` = 37 `tool` · 17
//! `canvas-game` · 1 `calendar`; `category` = 13 distinct publisher words, which
//! happen to partition the corpus (the five game-ish ones hold exactly the 17
//! canvas games) — ⚠ **and that is a property of this corpus, not a rule.**
//! Deriving the set from `category` would re-sort a person's apps between sets
//! the day a publisher renames one, which moves the paths their saves live at.
//! §7 is *declared, never derived*; this is the same sentence one axis over.
//!
//! ⇒ [`set_for_release`] answers it **without a heuristic on a publisher's
//! value**, and the degradation it accepts is named there. Routed to arch as
//! `A-113`; this is the host-side answer while that is open.
//!
//! ## ⭐⭐ Several publishers, one list — and R1 arrives with it (`B-76`)
//!
//! The list spans **every** registered publisher ([`crate::shell::views::games::app_sources`]),
//! because the publisher travels with the app and a deployment that registers
//! three origins has three publishers' apps to show. Everything here was built
//! for that; what the fan-out newly makes *reachable* is **R1**:
//!
//! > **R1** An app's identity is `{publisher, id}` … Two publishers' apps with
//! > the same `id` are different apps.
//!
//! So two publishers listing `chess` is **two cards, both kept** — suppressing
//! one would be the defect R1 names. Three consequences, each paid for here:
//!
//! 1. [`LauncherApp::selection_key`] carries the publisher, so a click names
//!    one app. The unqualified forms a persisted selection holds still resolve
//!    ([`Launcher::find`]);
//! 2. the shadow rule is matched **per publisher** — without that, P's §2 entry
//!    silently suppresses Q's deployed app of the same id;
//! 3. ⛔ **their private state still collides.** [`LauncherApp::key`] — and
//!    every save path under it — is keyed by `id` alone, which is exactly R12's
//!    *unattributed* population. That is `B-74`, it moves a person's bytes (R8),
//!    and it is not done here. [`LauncherNote::IdClaimedBySeveralPublishers`]
//!    exists so the gap is **loud** instead of latent.
//!
//! ## What this module does NOT decide
//!
//! Whether an app can run (that is [`crate::domain::apps::view`] and R4), what is
//! granted (§2.5, unbuilt), or what to fetch (the window's, because a fetch is
//! a spawn). ⚠ And **no payload bytes reach this model** — a launcher that
//! resolved payloads to list apps would reassemble every app on every open.

use entity_hash::Hash;

use crate::domain::apps::catalog::{self, AppCatalog as ApplicationCatalog, CatalogEntry, EntryError};
use crate::domain::apps::format::{AppCatalog as DeployedCatalog, AppEntry};
use crate::domain::apps::paths;
use entity_sdk_port::port::HostPeer;

/// Where one set's apps are published from — the window's half of the read,
/// passed in so this module stays free of origin resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetOrigin {
    pub set: &'static str,
    /// One publisher this set's apps may come from
    /// (`crate::shell::views::games::app_sources`, which emits one row per publisher).
    pub apps_peer: String,
    /// Its origin, when it is not this profile's own tree.
    pub origin: Option<String>,
}

/// **What makes one app runnable** — and the asymmetry between the two arms is
/// the whole point of the cutover, so it is in the type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppPin {
    /// ⏳ The deployed shape: **the catalog entry itself** is what the player is
    /// built from — its `reach`, `requires`, `files`, `workspace` and `assets`
    /// are the declarations, and its bytes are found by a path convention with
    /// nothing pinning them. That is `AP30`'s cache shape and §2 exists to
    /// replace it; it is carried whole because every one of those fields has a
    /// live reader today.
    ///
    /// ⭐ **The second field is the catalog's own vocabulary**, carried because
    /// the entry alone cannot answer the question it decides: an absent `x-wasm`
    /// means *the publisher said no* in a catalog that speaks the key and *the
    /// shape could not say it* in one that does not, and those grant different
    /// policies ([`crate::domain::apps::app_reach::Requires::granted_for_deployed`], `B-82`).
    /// It rides here rather than on [`LauncherApp`] because it is meaningless on
    /// the [`Self::Release`] arm — a release declares `requires` outright.
    Deployed(Box<AppEntry>, crate::domain::apps::app_reach::CatalogVocabulary),
    /// §2.4: the **authoritative** release hash (R3). Nothing else from the
    /// catalog entry decides anything — the display copies here are display
    /// copies, and `crate::domain::apps::view::read_app` reads the declarations off the
    /// release this names.
    Release(Hash),
}

impl AppPin {
    /// The release hash, for the §2 arm. `None` on the deployed shape, which is
    /// the fact that makes a returning profile's app code unverifiable.
    pub fn release(&self) -> Option<Hash> {
        match self {
            Self::Deployed(..) => None,
            Self::Release(h) => Some(*h),
        }
    }

    /// Which shape this app was read from, for the surface and the gates.
    pub fn shape(&self) -> Shape {
        match self {
            Self::Deployed(..) => Shape::Deployed,
            Self::Release(_) => Shape::Application,
        }
    }
}

/// Which of the two shapes answered. ⏳ Both arms live for exactly as long as
/// [`catalog::DUAL_READ_UNTIL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// `app/app-catalog` at `/{peer}/apps/{set}/catalog`.
    Deployed,
    /// `app/application/catalog` at `/{publisher}/app/application/catalog`.
    Application,
}

/// One app as the launcher lists it: where it came from, what it looks like, and
/// what makes it runnable.
///
/// ⚠ **The publisher travels with the app, not with the set.** §2.4's catalog is
/// one per publisher and the set is this host's own grouping, so an entry read
/// from publisher P's catalog can be grouped into a set whose *source* resolved
/// to Q. Reading the publisher off the set is then wrong by one hop — and it is
/// the kind of wrong that fetches the right bytes from the wrong host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherApp {
    /// The launcher's own grouping — [`set_for_release`] for the §2 arm, the
    /// catalog's own path for the deployed one.
    pub set: &'static str,
    pub id: String,
    /// Whose catalog listed it, and whose tree its bytes live in (ours, at
    /// their paths, per core §1.4).
    pub publisher: String,
    /// The publisher's origin, or `None` for this profile's own tree.
    pub origin: Option<String>,
    pub name: String,
    pub description: String,
    pub glyph: Option<String>,
    pub icon: Option<String>,
    pub category: Option<String>,
    /// The display copy of the app's `tags` (`B-146`) — what
    /// [`crate::domain::apps::facets`] reads for the category facet, the maturity
    /// marker and the search box. Empty when the publisher wrote none.
    pub tags: Vec<String>,
    pub pin: AppPin,
}

impl LauncherApp {
    /// The category value the chips fold: a `category:` tag first, then the
    /// `category` field ([`crate::domain::apps::facets::category_of`]).
    #[cfg(test)]
    pub fn chip_category(&self) -> Option<&str> {
        crate::domain::apps::facets::category_of(&self.tags, self.category.as_deref())
    }

    /// What the chip row reads off this app (`B-257`: its tags too).
    #[cfg(test)]
    pub fn chip_entry(&self) -> crate::domain::apps::category::Entry<'_> {
        crate::domain::apps::category::Entry { set: self.set, category: self.chip_category(), tags: &self.tags }
    }
}

impl LauncherApp {
    /// ⭐ R12's state key, `{id}-{h}` — what this app's saves, backups,
    /// workspace and window size hang off (`S-1`). A function of `{publisher,
    /// id}` only: never the set, never the release.
    pub fn state_key(&self) -> String {
        crate::domain::apps::identity::state_key_segment(&self.publisher, &self.id)
    }

    /// `"{set}/{id}@{publisher}"` — **what names ONE app when several
    /// publishers are listed** (R1: *two publishers' apps with the same `id`
    /// are different apps*).
    ///
    /// ⚠ **`@` because an app id cannot contain one** ([`crate::domain::apps::release::is_app_id`]
    /// is `[a-z0-9-]`) and neither can a Base58 peer-id, so the split is exact.
    /// R12's `{id}-{h}` form is **not** reused here on purpose: `-` is legal
    /// inside an id (`world-weather`, `tiny-core-linux`), so that form is
    /// unambiguous to *write* and not to *parse back*, which is all a storage
    /// path ever needs and not enough for a selection.
    ///
    /// ⭐ **Always qualified, never only-when-ambiguous.** A key whose shape
    /// depended on whether a sibling entry happened to exist is a value whose
    /// meaning changes with unrelated state — and it would be written by the
    /// render that could see the sibling and read by one that could not.
    /// [`Launcher::find`] accepts the unqualified forms a persisted selection
    /// already carries, so nothing has to be migrated.
    pub fn selection_key(&self) -> String {
        selection_key(self.set, &self.id, &self.publisher)
    }
}

/// [`LauncherApp::selection_key`] from loose parts — **the one place the
/// selection vocabulary is spelled.**
///
/// ⚠ It exists as a free function because the *writer* is `dom::games`, which
/// renders a display slice ([`crate::shell::dom::games::GridCard`]) and not a
/// `LauncherApp`. Spelling the format string there instead would be a contract
/// between two files that no compiler maintains — this crate has two of those
/// already (the routing mirror, the frame wedge), each carrying a note telling
/// the next reader to grep both together. One function means there is nothing to
/// grep.
pub fn selection_key(set: &str, id: &str, publisher: &str) -> String {
    format!("{set}/{id}@{publisher}")
}

/// Split a selection's id part into `(id, Some(publisher))` or `(id, None)`.
///
/// The one place the `@` vocabulary is parsed, so the three accepted forms
/// cannot drift between [`Launcher::find`] and anything else that needs them.
fn split_publisher(id_part: &str) -> (&str, Option<&str>) {
    match id_part.split_once('@') {
        Some((id, publisher)) if !id.is_empty() && !publisher.is_empty() => (id, Some(publisher)),
        // A trailing or leading `@` is a malformed key; treat it as the
        // unqualified form rather than matching nothing, for the same reason
        // `parse_selection` returns a bare id instead of refusing — a returning
        // person should land on their app, not on the grid for a reason they
        // cannot see.
        _ => (id_part, None),
    }
}

/// Something the read could not use, or used over something else. **Carried,
/// not logged** — `apps::catalog`'s rule, for the same reason: a launcher has a
/// sentence to say with it, and the thing we were measured on in `B-69` was a
/// refusal nobody could see the reason for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherNote {
    /// A §2.4 entry that could not be read (the id when it had one).
    Unreadable { publisher: String, id: Option<String>, why: EntryError },
    /// **One publisher** described the same `{set}/{id}` in two shapes and this
    /// one lost. The winner's shape is named so *"why is this app's old icon
    /// showing"* has an answer.
    ///
    /// ⚠ `publisher` is not decoration: once the list spans publishers, *"both
    /// shapes list `chess`"* is only a statement about a shape if it says
    /// **whose** `chess`.
    Shadowed { set: &'static str, id: String, publisher: String, loser: Shape, winner: Shape },
    /// ⛔ **A publisher whose §2.4 catalog this profile holds still has an older
    /// per-set catalog listing `{set}/{id}`, and §2.4 no longer lists it** —
    /// not shown (`B-281`). A held per-set list is never re-fetched once §2.4
    /// answers, so without this rule a returning profile showed every app the
    /// publisher had since dropped, beside the ones it publishes now.
    Withdrawn { set: &'static str, id: String, publisher: String },
    /// ⭐ **Several publishers list the same `id` in the same set** — R1's own
    /// case (*"otherwise the second publisher of `calculator` overwrites the
    /// first everywhere"*), reachable for the first time now that the list
    /// spans every registered publisher.
    ///
    /// ⚠ **Both are KEPT.** R1 makes them different apps, so suppressing one
    /// would be the bug, not the fix — [`LauncherApp::selection_key`] is what
    /// tells them apart. This note exists because the two still key the same
    /// *private state* (`LauncherApp::key`, R12-unattributed, `B-74`), and an
    /// operator deserves to know before two apps share one save.
    IdClaimedBySeveralPublishers { set: &'static str, id: String, publishers: Vec<String> },
}

impl std::fmt::Display for LauncherNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable { publisher, id, why } => match id {
                Some(id) => write!(f, "{publisher}'s catalog entry {id:?} could not be read: {why}"),
                None => write!(f, "an entry in {publisher}'s catalog could not be read: {why}"),
            },
            Self::Shadowed { set, id, publisher, loser, winner } => write!(
                f,
                "{publisher} lists {set}/{id} in both shapes; the {winner:?} listing is used and \
                 the {loser:?} one is not"
            ),
            Self::Withdrawn { set, id, publisher } => write!(
                f,
                "{publisher}'s catalog no longer lists {set}/{id}; its older per-set listing is not shown"
            ),
            Self::IdClaimedBySeveralPublishers { set, id, publishers } => write!(
                f,
                "{} publishers each list {set}/{id} ({}) — R1 makes them different apps and both \
                 are shown, but this host still keys their saves by id alone (R12, B-74)",
                publishers.len(),
                publishers.join(", "),
            ),
        }
    }
}

/// The launcher's whole read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launcher {
    /// Every app, in set order ([`paths::APP_SETS`]) and within a set the
    /// catalog's own order — so the grid is stable across renders.
    pub apps: Vec<LauncherApp>,
    pub notes: Vec<LauncherNote>,
}

impl Launcher {
    /// The app a selection names, or `None` for the grid. **Three forms, and
    /// the two unqualified ones are what a persisted selection carries:**
    ///
    /// | form | written by |
    /// |---|---|
    /// | `{set}/{id}@{publisher}` | ⭐ every card today ([`LauncherApp::selection_key`]) — the only form that names one app when several publishers are listed (R1) |
    /// | `{set}/{id}` | a card drawn before the list spanned publishers |
    /// | `{id}` | the pre-merge Games / Apps windows |
    ///
    /// ⚠ **An unqualified selection with several publishers' apps under that id
    /// resolves to the first in list order**, which is publisher-id sorted and
    /// therefore stable across renders — not *correct*, because nothing in the
    /// stored value says which was meant. It is the honest reading of a value
    /// written when the question could not be asked, and it beats bouncing a
    /// returning person to the grid. The first qualified click rewrites it.
    pub fn find(&self, selection: &str) -> Option<&LauncherApp> {
        let (want_set, id_part) = match selection.split_once('/') {
            Some((s, i)) if !i.is_empty() => (s, i),
            _ if !selection.is_empty() => ("", selection),
            _ => return None,
        };
        let (want_id, want_publisher) = split_publisher(id_part);
        self.apps.iter().find(|a| {
            a.id == want_id
                && (want_set.is_empty() || a.set == want_set)
                && want_publisher.is_none_or(|p| a.publisher == p)
        })
    }

    /// Whether any app came off the §2 shape — what a surface uses to say which
    /// convention this deployment is on, and what the gates assert.
    #[cfg(test)]
    pub fn reads_releases(&self) -> bool {
        self.apps.iter().any(|a| a.pin.shape() == Shape::Application)
    }
}

/// ⛔⛔ **Which set an app read off a §2.4 catalog belongs to.**
///
/// The module doc has the finding: the §2 shape cannot say, and the set keys
/// every path a person's own state lives at. So the rule is written to **never
/// move an app that has state**, and never to guess from a publisher's value:
///
/// 1. ⏳ **the set a deployed catalog of this publisher in *this profile* lists
///    it in**, in [`paths::APP_SETS`] order. This is the cohort that has saves —
///    the two are durable in the same store and arrive and leave together — so
///    the cutover cannot orphan one;
/// 2. ⇒ otherwise [`paths::APPS_SET`], the launcher's general set.
///
/// ⚠⚠ **What rule 2 accepts, said out loud:** a profile with no deployed
/// catalog for this publisher — a *new* visitor after the writer flips — puts
/// every app in `apps`, so a canvas game lands under Apps and in the `other`
/// chip rather than under Games. Nothing is lost and nothing is misfiled for
/// anybody who already has saves; what degrades is a grouping, for new profiles,
/// and it degrades **visibly**. The alternative was folding five publisher
/// category words into the Games chip, which re-sorts a returning person's apps
/// (and their save paths) on a publisher's rename. `A-113` is the ask that
/// retires this; the end state if arch rules *host-side grouping* is a category
/// fold **plus** R12's re-key, so that a regrouping stops moving state at all.
pub fn set_for_release(port: &dyn HostPeer, publisher: &str, id: &str) -> &'static str {
    for set in paths::APP_SETS {
        let Some(entity) = port.read(&paths::catalog_path(publisher, set)).entity() else {
            continue;
        };
        if DeployedCatalog::from_entity(&entity).entries.iter().any(|e| e.id == id) {
            return set;
        }
    }
    paths::APPS_SET
}

/// Read the launcher's list off everything this profile holds.
///
/// ⚠ **§2.4's catalog is read once per PUBLISHER, not once per set** — it is one
/// catalog for the publisher's whole list (§2.4) and two sets commonly resolve
/// to the same peer, so reading it per set would list every app twice.
pub fn read_launcher(port: &dyn HostPeer, sources: &[SetOrigin]) -> Launcher {
    let mut out: Vec<LauncherApp> = Vec::new();
    let mut notes: Vec<LauncherNote> = Vec::new();

    // ── §2.4, per publisher ────────────────────────────────────────────────
    let mut done: Vec<&str> = Vec::new();
    // Every publisher whose §2.4 catalog this profile holds — read, even if it
    // lists nothing: an empty catalog says *I publish nothing*, not *fall back*.
    let mut on_application: Vec<&str> = Vec::new();
    for src in sources {
        if done.contains(&src.apps_peer.as_str()) {
            continue;
        }
        done.push(&src.apps_peer);
        let Some(entity) = port.read(&catalog::catalog_path(&src.apps_peer)).entity() else {
            continue;
        };
        // ⏳ The dual read dispatches on the entity TYPE and never sniffs
        // fields (`A-106`). A legacy entity at the §2 path is not a §2 catalog
        // and is not read as one here; the deployed arm below reads the
        // deployed path.
        let Ok(cat) = ApplicationCatalog::from_entity(&entity) else {
            continue;
        };
        on_application.push(&src.apps_peer);
        for d in &cat.dropped {
            notes.push(LauncherNote::Unreadable {
                publisher: src.apps_peer.clone(),
                id: d.id.clone(),
                why: d.why.clone(),
            });
        }
        for entry in &cat.entries {
            out.push(application_app(port, &src.apps_peer, src.origin.clone(), entry));
        }
    }

    // ── the deployed shape, per set ────────────────────────────────────────
    //
    // ⭐⭐ **Read every deployed catalog FIRST, because the one bit the player
    // needs is not answerable from the catalog in front of it** (`B-82`).
    //
    // [`crate::domain::apps::app_reach::CatalogVocabulary`] asks *can this producer's build
    // say `wasm` and `worker` at all* — and a deployed catalog is keyed by
    // **(publisher, set)** while the answer is a property of the **publisher's
    // build**. At `entity-apps` `fc6b7f343` all six declarers are
    // `type: "tool"` ⇒ the `apps` set, so deriving this per catalog reads the
    // `games` catalog as *"cannot say the words"* and **widens all 17 canvas
    // games** — the over-grant this change exists to retire, silently
    // reintroduced for a third of the corpus.
    //
    // ⇒ `AP78`: *adding a dimension to a cached thing — count the keys that
    // cover it, there is rarely one.* The key is the publisher.
    //
    // ⚠ **Per publisher, NOT across all of them.** One publisher shipping
    // `x-wasm` must not narrow another publisher's older catalog — that is
    // `B-76`'s lesson one field over: the moment this list fanned out past a
    // single publisher, anything not keyed by publisher started crossing
    // between them.
    let mut catalogs: Vec<(&SetOrigin, DeployedCatalog)> = Vec::new();
    for src in sources {
        if let Some(entity) = port.read(&paths::catalog_path(&src.apps_peer, src.set)).entity() {
            catalogs.push((src, DeployedCatalog::from_entity(&entity)));
        }
    }
    let vocabulary_of = |publisher: &str| {
        crate::domain::apps::app_reach::CatalogVocabulary::of(
            catalogs
                .iter()
                .filter(|(s, _)| s.apps_peer == publisher)
                .flat_map(|(_, c)| c.entries.iter().map(|e| &e.requires)),
        )
    };

    for (src, catalog) in &catalogs {
        let vocabulary = vocabulary_of(&src.apps_peer);
        for entry in catalog.entries.iter().cloned() {
            // ⭐ The new shape wins — see the module doc.
            //
            // ⚠ **Matched on the PUBLISHER too, and it was not before.** The
            // rule is *one publisher described in two shapes*; without the
            // publisher it also fires across publishers, and then P's §2 entry
            // silently suppresses Q's deployed app of the same id — which R1
            // says is a different app. Unreachable while the list showed one
            // publisher; reachable the moment it fanned out (`B-76`).
            if let Some(won) = out
                .iter()
                .find(|a| a.set == src.set && a.id == entry.id && a.publisher == src.apps_peer)
            {
                notes.push(LauncherNote::Shadowed {
                    set: src.set,
                    id: entry.id.clone(),
                    publisher: src.apps_peer.clone(),
                    loser: Shape::Deployed,
                    winner: won.pin.shape(),
                });
                continue;
            }
            // ⛔ **And the rest of that publisher's per-set list goes too**
            // (`B-281`): its §2.4 catalog is the whole of what it publishes, so
            // an id only the old list names is one it dropped. ⚠ The held
            // per-set catalog stays in the tree — [`set_for_release`] reads it
            // to keep a §2.4 app in the set its saves live under.
            //
            // ⚠ **Only for a copy held FROM AN ORIGIN.** That is the defect: a
            // fetched per-set list that nothing re-fetches once §2.4 answers. The
            // local arm (`origin: None`) is this profile's own tree, where both
            // shapes are authored here and both are current — the mid-cutover
            // state the demo fixture and its e2e gates build.
            if src.origin.is_some() && on_application.contains(&src.apps_peer.as_str()) {
                notes.push(LauncherNote::Withdrawn {
                    set: src.set,
                    id: entry.id.clone(),
                    publisher: src.apps_peer.clone(),
                });
                continue;
            }
            out.push(LauncherApp {
                set: src.set,
                id: entry.id.clone(),
                publisher: src.apps_peer.clone(),
                origin: src.origin.clone(),
                name: entry.name.clone(),
                description: entry.description.clone(),
                glyph: entry.glyph.clone(),
                icon: entry.icon.clone(),
                category: entry.category.clone(),
                tags: entry.tags.clone(),
                pin: AppPin::Deployed(Box::new(entry), vocabulary),
            });
        }
    }

    // Set order, then each catalog's own order within a set — `push` order is
    // already the catalog's, so this only has to be stable.
    out.sort_by_key(|a| paths::APP_SETS.iter().position(|s| *s == a.set).unwrap_or(usize::MAX));

    // ⭐ R1's case, DERIVED from the list we actually built rather than from
    // what the caller passed us (`AP77`: a check that lists its own population
    // goes quiet the day the population moves). Reachable only since the list
    // spans every registered publisher — one publisher cannot collide with
    // itself, because a §2.4 catalog is a map keyed by id.
    notes.extend(id_collisions(&out));

    Launcher { apps: out, notes }
}

/// One note per `{set}/{id}` that more than one publisher claims.
///
/// Pure and over the FINAL list, so it covers both shapes and every source —
/// and so it cannot disagree with what the grid renders.
fn id_collisions(apps: &[LauncherApp]) -> Vec<LauncherNote> {
    let mut seen: Vec<(&'static str, &str, Vec<String>)> = Vec::new();
    for a in apps {
        match seen.iter_mut().find(|(set, id, _)| *set == a.set && *id == a.id.as_str()) {
            Some((_, _, publishers)) => {
                if !publishers.contains(&a.publisher) {
                    publishers.push(a.publisher.clone());
                }
            }
            None => seen.push((a.set, &a.id, vec![a.publisher.clone()])),
        }
    }
    seen.into_iter()
        .filter(|(_, _, publishers)| publishers.len() > 1)
        .map(|(set, id, publishers)| LauncherNote::IdClaimedBySeveralPublishers {
            set,
            id: id.to_string(),
            publishers,
        })
        .collect()
}

/// One §2.4 entry as a launcher row. ⚠ **Display copies only** (§2.4: *"so a
/// launcher renders without fetching every release"*), and `A-92`'s
/// `description` is why a card can be drawn at all without one.
fn application_app(
    port: &dyn HostPeer,
    publisher: &str,
    origin: Option<String>,
    entry: &CatalogEntry,
) -> LauncherApp {
    LauncherApp {
        set: set_for_release(port, publisher, &entry.id),
        id: entry.id.clone(),
        publisher: publisher.to_string(),
        origin,
        // A catalog entry may carry no display copy at all (every one of them
        // is optional in §2.4). The id is the honest fallback for a name —
        // never a blank card, and never a fetch of the release to fill it,
        // which is the cost `A-92` was raised about.
        name: entry.name.clone().unwrap_or_else(|| entry.id.clone()),
        description: entry.description.clone().unwrap_or_default(),
        glyph: entry.glyph.clone(),
        // ⚠ §2.4 carries no `icon` — only §2.1's release does, and reading one
        // would cost a fetch per card. The badge falls back to the glyph, then
        // to the name's first letter, which is `dom::games::icon_inner`'s
        // existing ladder.
        icon: None,
        category: entry.category.clone(),
        tags: entry.tags.clone(),
        pin: AppPin::Release(entry.release),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use crate::domain::apps::format::{AppBundle, AppSize};
    use crate::domain::apps::mint::{mint_set, SourceDeclarations};
    use std::collections::BTreeMap;

    fn entry(id: &str, name: &str) -> AppEntry {
        AppEntry {
            id: id.into(),
            name: name.into(),
            description: format!("{name} does a thing"),
            category: Some("puzzle".into()),
            glyph: Some("◆".into()),
            size: Some(AppSize { width: Some(640), height: None }),
            ..Default::default()
        }
    }

    /// Seed the deployed shape for one set, as `apps::ingest` projects it.
    fn seed_deployed(peers: &Peers, publisher: &str, set: &str, entries: Vec<AppEntry>) {
        seed_deployed_held_by(peers, publisher, publisher, set, entries)
    }

    /// ⚠ **`holder` is the store the bytes live IN; `publisher` is whose paths
    /// they live AT.** The two are the same only for this profile's own apps —
    /// a foreign publisher's catalog is cached in MY tree at THEIR paths (core
    /// §1.4), which is what `read_launcher` reads and what every multi-publisher
    /// test has to stage. Seeding into the publisher's own store instead writes
    /// somewhere the reader never looks, and the test reds with an empty list.
    fn seed_deployed_held_by(
        peers: &Peers,
        holder: &str,
        publisher: &str,
        set: &str,
        entries: Vec<AppEntry>,
    ) {
        let catalog = DeployedCatalog { entries };
        for e in &catalog.entries {
            peers.seed_write(
                holder,
                paths::bundle_path(publisher, set, &e.id),
                AppBundle::new("<!doctype html>").to_entity(),
            );
        }
        peers.seed_write(holder, paths::catalog_path(publisher, set), catalog.to_entity());
    }

    /// Seed the §2 shape **through the minter**, so the reader cannot drift
    /// from the writer (`view.rs`'s rule).
    fn seed_application(peers: &Peers, publisher: &str, entries: Vec<AppEntry>) {
        seed_application_held_by(peers, publisher, publisher, entries)
    }

    /// [`seed_application`] with the holder and the publisher split — see
    /// [`seed_deployed_held_by`] for why they are two things.
    fn seed_application_held_by(
        peers: &Peers,
        holder: &str,
        publisher: &str,
        entries: Vec<AppEntry>,
    ) {
        let mut ing = crate::domain::apps::ingest::IngestedApps::default();
        let mut decls = BTreeMap::new();
        for e in entries {
            ing.bundles.push((e.id.clone(), AppBundle::new("<!doctype html><title>a</title>")));
            decls.insert(
                e.id.clone(),
                SourceDeclarations { version: Some("1.0.0".into()), ..Default::default() },
            );
            ing.catalog.entries.push(e);
        }
        let (minted, cat, refusals) =
            mint_set(publisher, Some("Us".into()), &ing, &decls).expect("no R7 violation");
        assert!(refusals.is_empty(), "{refusals:?}");
        for e in crate::domain::apps::mint::content_closure(&minted) {
            crate::domain::feed::feed_read::block_on(peers.seed_content_kept(holder, e)).expect("kept");
        }
        for app in &minted {
            peers.seed_write(holder, app.release_path(), app.entity.clone());
        }
        peers.seed_write(holder, catalog::catalog_path(publisher), cat.to_entity());
    }

    /// This profile's own tree — `origin: None`, the local arm.
    fn sources(me: &str) -> Vec<SetOrigin> {
        paths::APP_SETS
            .iter()
            .map(|set| SetOrigin { set, apps_peer: me.to_string(), origin: None })
            .collect()
    }

    /// The `(set x publisher)` product `views::games::set_origins` hands us —
    /// built the same way here so the model's tests exercise the shape the
    /// window actually passes, not a tidier one.
    fn sources_over(publishers: &[&str]) -> Vec<SetOrigin> {
        paths::APP_SETS
            .iter()
            .flat_map(|set| {
                publishers.iter().map(move |p| SetOrigin {
                    set,
                    apps_peer: (*p).to_string(),
                    origin: Some(format!("http://{p}.example")),
                })
            })
            .collect()
    }

    /// The deployed shape alone reads exactly as it always did, including the
    /// entry the player is built from.
    #[tokio::test]
    async fn the_deployed_shape_lists_and_carries_its_whole_entry() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_deployed(&peers, &me, paths::GAMES_SET, vec![entry("war", "War")]);
        seed_deployed(&peers, &me, paths::APPS_SET, vec![entry("calculator", "Calculator")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        assert_eq!(l.apps.len(), 2);
        assert!(!l.reads_releases());
        assert_eq!(l.find("games/war").unwrap().name, "War");
        assert_eq!(l.find("war").unwrap().set, paths::GAMES_SET, "a bare id still resolves");
        // ⭐ The deployed arm carries the entry itself, because every runtime
        // declaration a legacy app has is on it.
        match &l.find("apps/calculator").unwrap().pin {
            AppPin::Deployed(e, _) => assert_eq!(e.size, Some(AppSize { width: Some(640), height: None })),
            other => panic!("{other:?}"),
        }
        assert!(l.notes.is_empty());
    }

    /// ⭐ **The §2 shape lists, with the release pinned and no payload touched.**
    #[tokio::test]
    async fn the_application_shape_lists_from_its_display_copies_and_pins_the_release() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_application(&peers, &me, vec![entry("chess", "Chess")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        assert_eq!(l.apps.len(), 1);
        assert!(l.reads_releases());
        let app = &l.apps[0];
        assert_eq!((app.id.as_str(), app.name.as_str()), ("chess", "Chess"));
        assert_eq!(app.description, "Chess does a thing", "A-92's display copy");
        assert_eq!(app.category.as_deref(), Some("puzzle"));
        // The pin is the authoritative release (R3), and it is the hash the
        // catalog named — so `view::read_app` verifies against what we asked.
        let pinned = app.pin.release().expect("the §2 arm pins a release");
        let cat = ApplicationCatalog::from_entity(
            &peers.get_entity(&me, &catalog::catalog_path(&me)).unwrap(),
        )
        .unwrap();
        assert_eq!(pinned, cat.entry("chess").unwrap().release);
        // ⛔ And the row is reachable WITHOUT the release being read: the
        // declarations are not on it, by construction.
        assert!(matches!(app.pin, AppPin::Release(_)));
    }

    /// ⭐ `B-146` §4: `tags` reach the launcher row on **both** arms — the
    /// deployed entry, and §2 through the minter (manifest → release → catalog
    /// entry → row) — and the chips fold the `category:` tag over the field.
    #[tokio::test]
    async fn tags_reach_the_launcher_row_on_both_arms() {
        let tagged = |id: &str, name: &str| AppEntry {
            tags: vec!["category:games".into(), "maturity:labs".into()],
            ..entry(id, name)
        };
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        // The deployed arm from a publisher with no §2.4 catalog: one that has
        // one lists nothing from its per-set list (`B-281`).
        let legacy = Peers::new_direct().primary_peer_id().to_string();
        seed_deployed_held_by(&peers, &me, &legacy, paths::APPS_SET, vec![tagged("calculator", "Calculator")]);
        seed_application(&peers, &me, vec![tagged("chess", "Chess"), entry("sudoku", "Sudoku")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources_over(&[me.as_str(), legacy.as_str()]));
        let want = vec!["category:games".to_string(), "maturity:labs".to_string()];
        let calc = l.find("apps/calculator").unwrap();
        assert!(matches!(calc.pin, AppPin::Deployed(..)));
        assert_eq!(calc.tags, want, "the deployed arm");
        let chess = l.apps.iter().find(|a| a.id == "chess").unwrap();
        assert!(matches!(chess.pin, AppPin::Release(_)));
        assert_eq!(chess.tags, want, "the §2 arm, through the release and the catalog entry");
        assert_eq!(chess.chip_category(), Some("games"), "the facet wins over `puzzle`");
        let sudoku = l.apps.iter().find(|a| a.id == "sudoku").unwrap();
        assert!(sudoku.tags.is_empty());
        assert_eq!(sudoku.chip_category(), Some("puzzle"), "no tags: the field, as before");
    }

    /// ⭐⭐ **Mid-cutover, a profile holds both and the app appears ONCE** — from
    /// §2.4, with the suppression recorded rather than silent.
    #[tokio::test]
    async fn a_profile_holding_both_shapes_lists_each_app_once_and_the_release_wins() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        // The deployed catalog a returning profile still holds…
        seed_deployed(&peers, &me, paths::APPS_SET, vec![entry("calculator", "Old Calculator")]);
        // …and the publisher's flipped catalog, arriving over the same profile.
        seed_application(&peers, &me, vec![entry("calculator", "Calculator")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        assert_eq!(l.apps.len(), 1, "{:?}", l.apps);
        let app = &l.apps[0];
        assert_eq!(app.name, "Calculator", "the §2 listing is the one used");
        assert!(matches!(app.pin, AppPin::Release(_)));
        assert!(
            matches!(
                &l.notes[..],
                [LauncherNote::Shadowed {
                    set,
                    id,
                    publisher,
                    loser: Shape::Deployed,
                    winner: Shape::Application
                }] if *set == paths::APPS_SET && id == "calculator" && *publisher == me
            ),
            "{:?}",
            l.notes
        );
    }

    /// ⛔⛔ **`B-281`: a publisher's §2.4 catalog is the whole of its list** — a
    /// returning profile holding its September per-set list `{a, b, c}` and its
    /// §2.4 catalog `{a}` lists `a` alone, and says why `b` and `c` went. The
    /// held per-set catalog stays: [`set_for_release`] still reads it.
    ///
    /// Falsified by dropping the `on_application` arm: reds with three apps.
    /// The local arm keeps both shapes: see
    /// [`a_profile_holding_both_shapes_lists_each_app_once_and_the_release_wins`].
    #[tokio::test]
    async fn a_publisher_on_its_application_catalog_lists_nothing_from_its_older_per_set_list() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let publisher = Peers::new_direct().primary_peer_id().to_string();
        seed_deployed_held_by(
            &peers,
            &me,
            &publisher,
            paths::GAMES_SET,
            vec![entry("a", "A"), entry("b", "B"), entry("c", "C")],
        );
        seed_application_held_by(&peers, &me, &publisher, vec![entry("a", "A")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources_over(&[publisher.as_str()]));
        let ids: Vec<&str> = l.apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["a"], "{:?}", l.apps);
        assert!(matches!(l.apps[0].pin, AppPin::Release(_)));
        assert_eq!(l.apps[0].set, paths::GAMES_SET, "still filed where its saves live");
        let mut withdrawn: Vec<&str> = l
            .notes
            .iter()
            .filter_map(|n| match n {
                LauncherNote::Withdrawn { id, publisher: p, .. } if *p == publisher => Some(id.as_str()),
                _ => None,
            })
            .collect();
        withdrawn.sort();
        assert_eq!(withdrawn, ["b", "c"], "{:?}", l.notes);
        assert_eq!(set_for_release(&peers.folder_peer(&me), &publisher, "a"), paths::GAMES_SET);
    }

    /// ⭐ **This profile's OWN tree keeps both shapes** — `B-281` is about a copy
    /// fetched from an origin. The demo fixture's state: `war` only per-set, `chess`
    /// only in §2.4, one publisher, the local arm. Red when the rule ignored the arm
    /// (the e2e suite's four app-launch gates, 12-05).
    #[tokio::test]
    async fn the_local_arm_keeps_both_shapes_of_its_own_apps() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_deployed(&peers, &me, paths::GAMES_SET, vec![entry("war", "War")]);
        seed_application(&peers, &me, vec![entry("chess", "Chess")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        let mut ids: Vec<&str> = l.apps.iter().map(|a| a.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["chess", "war"], "{:?}", l.notes);
        assert!(!l.notes.iter().any(|n| matches!(n, LauncherNote::Withdrawn { .. })), "{:?}", l.notes);
    }

    /// ⛔ **An EMPTY §2.4 catalog means *I publish nothing*, not *fall back*.**
    #[tokio::test]
    async fn an_empty_application_catalog_lists_nothing_from_the_per_set_list() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let publisher = Peers::new_direct().primary_peer_id().to_string();
        seed_deployed_held_by(&peers, &me, &publisher, paths::APPS_SET, vec![entry("a", "A")]);
        seed_application_held_by(&peers, &me, &publisher, vec![]);

        let l = read_launcher(&peers.folder_peer(&me), &sources_over(&[publisher.as_str()]));
        assert!(l.apps.is_empty(), "{:?}", l.apps);
    }

    /// ⭐ **The dual read is unchanged for a publisher with no §2.4 catalog** —
    /// its per-set apps list, beside another publisher that has flipped.
    #[tokio::test]
    async fn a_publisher_without_an_application_catalog_still_lists_its_per_set_apps() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let flipped = Peers::new_direct().primary_peer_id().to_string();
        let legacy = Peers::new_direct().primary_peer_id().to_string();
        seed_deployed_held_by(&peers, &me, &flipped, paths::APPS_SET, vec![entry("old", "Old")]);
        seed_application_held_by(&peers, &me, &flipped, vec![entry("new", "New")]);
        seed_deployed_held_by(&peers, &me, &legacy, paths::APPS_SET, vec![entry("calc", "Calc")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources_over(&[flipped.as_str(), legacy.as_str()]));
        let mut got: Vec<(&str, &str)> =
            l.apps.iter().map(|a| (a.id.as_str(), a.publisher.as_str())).collect();
        got.sort();
        let mut want = vec![("calc", legacy.as_str()), ("new", flipped.as_str())];
        want.sort();
        assert_eq!(got, want);
    }

    /// ⭐⭐ **`B-76`: three publishers, one grid, every app listed and each
    /// attributed to the peer whose catalog listed it.**
    ///
    /// Falsified by handing `read_launcher` one publisher's `SetOrigin` rows
    /// instead of three — reds on the count, which is what the single-source
    /// `app_source` produced for a three-origin deployment.
    #[tokio::test]
    async fn several_publishers_merge_into_one_list_each_app_keeping_its_own_publisher() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let editors = Peers::new_direct().primary_peer_id().to_string();
        let weather = Peers::new_direct().primary_peer_id().to_string();

        // Two foreign publishers, cached in MY tree at THEIR paths, plus one of
        // our own — the shape a deployment with three registered origins has.
        seed_application_held_by(&peers, &me, &editors, vec![entry("wordsmith", "Wordsmith")]);
        seed_application_held_by(&peers, &me, &weather, vec![entry("us-weather", "US Weather")]);
        seed_application(&peers, &me, vec![entry("calculator", "Calculator")]);

        let l = read_launcher(&peers.folder_peer(&me),
            &sources_over(&[me.as_str(), editors.as_str(), weather.as_str()]),
        );

        let mut got: Vec<(&str, &str)> =
            l.apps.iter().map(|a| (a.id.as_str(), a.publisher.as_str())).collect();
        got.sort();
        let mut want = vec![
            ("calculator", me.as_str()),
            ("us-weather", weather.as_str()),
            ("wordsmith", editors.as_str()),
        ];
        want.sort();
        assert_eq!(got, want, "one list over three publishers, each app attributed");

        // ⚠ The ORIGIN travels with the app too — reading it off the set is the
        // hop that fetches the right bytes from the wrong host.
        for app in &l.apps {
            assert_eq!(app.origin.as_deref(), Some(format!("http://{}.example", app.publisher).as_str()));
        }
        assert!(l.notes.is_empty(), "no collisions among distinct ids: {:?}", l.notes);
    }

    /// ⭐⭐ **R1 — two publishers of `chess` are two apps, both shown, and a
    /// click names ONE of them.**
    ///
    /// This is the case the fan-out newly makes reachable, and the one that
    /// would otherwise be two indistinguishable cards sharing a selection.
    #[tokio::test]
    async fn two_publishers_of_one_id_are_two_apps_and_the_selection_tells_them_apart() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let a = Peers::new_direct().primary_peer_id().to_string();
        let b = Peers::new_direct().primary_peer_id().to_string();
        let (first, second) = if a < b { (&a, &b) } else { (&b, &a) };

        seed_application_held_by(&peers, &me, first, vec![entry("chess", "Chess")]);
        seed_application_held_by(&peers, &me, second, vec![entry("chess", "Chess Deluxe")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources_over(&[first.as_str(), second.as_str()]));
        assert_eq!(l.apps.len(), 2, "R1: different apps, both kept — {:?}", l.apps);

        // Each selection key resolves to its own publisher's app…
        for app in &l.apps {
            let found = l.find(&app.selection_key()).expect("its own key resolves");
            assert_eq!(found.publisher, app.publisher);
            assert_eq!(found.name, app.name);
        }
        // …and the two keys are different, which is the whole point.
        assert_ne!(l.apps[0].selection_key(), l.apps[1].selection_key());

        // The unqualified form a persisted selection carries still resolves,
        // deterministically, to the first in list order (publisher-id sorted).
        let legacy = l.find(&format!("{}/chess", paths::APPS_SET)).expect("legacy form resolves");
        assert_eq!(&legacy.publisher, first, "stable, and stated in `find`'s doc");

        // ⛔ And the collision is LOUD, because their saves still share a key.
        assert!(
            matches!(
                &l.notes[..],
                [LauncherNote::IdClaimedBySeveralPublishers { set, id, publishers }]
                    if *set == paths::APPS_SET && id == "chess" && publishers.len() == 2
            ),
            "{:?}",
            l.notes
        );
    }

    /// ⛔ **One publisher's §2 entry must not shadow ANOTHER publisher's
    /// deployed app of the same id** — the shadow rule is *one publisher in two
    /// shapes*, and it was matched publisher-blind until `B-76`.
    ///
    /// Falsified by dropping `&& a.publisher == src.apps_peer` from the shadow
    /// find: reds with one app where two are declared, and a `Shadowed` note
    /// about an app nobody shadowed.
    #[tokio::test]
    async fn a_release_from_one_publisher_does_not_shadow_another_publishers_deployed_app() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let flipped = Peers::new_direct().primary_peer_id().to_string();
        let legacy = Peers::new_direct().primary_peer_id().to_string();

        seed_application_held_by(&peers, &me, &flipped, vec![entry("calculator", "Calculator")]);
        seed_deployed_held_by(
            &peers,
            &me,
            &legacy,
            paths::APPS_SET,
            vec![entry("calculator", "Calculator (legacy publisher)")],
        );

        let l = read_launcher(&peers.folder_peer(&me), &sources_over(&[flipped.as_str(), legacy.as_str()]));
        assert_eq!(l.apps.len(), 2, "two publishers, two apps — {:?}", l.apps);
        assert!(
            !l.notes.iter().any(|n| matches!(n, LauncherNote::Shadowed { .. })),
            "nothing was shadowed; these are different apps (R1) — {:?}",
            l.notes
        );
    }

    /// ⛔⛔ **The set finding's gate: a cutover does not move an app that has
    /// state.** The deployed catalog puts `war` in `games`; after the flip the
    /// §2 catalog says nothing about sets, and the row stays in `games` — so the
    /// save, the backups, the workspace and the size key keep their paths.
    #[tokio::test]
    async fn an_app_the_deployed_catalog_filed_under_games_stays_under_games() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_deployed(&peers, &me, paths::GAMES_SET, vec![entry("war", "War")]);
        seed_application(&peers, &me, vec![entry("war", "War"), entry("calculator", "Calculator")]);

        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        let war = l.find("games/war").expect("war is still a game");
        assert!(matches!(war.pin, AppPin::Release(_)), "and it runs off the release now");
        // ⚠ The one the deployed catalog never listed takes rule 2.
        assert_eq!(l.find("apps/calculator").expect("the new app is listed").set, paths::APPS_SET);
        assert_eq!(set_for_release(&peers.folder_peer(&me), &me, "nobody-listed-this"), paths::APPS_SET);
    }

    /// ⚠ **§2.4's catalog is per publisher, so it is read once even though two
    /// sets resolve to the same peer** — the duplicate-every-app bug.
    #[tokio::test]
    async fn one_publishers_catalog_is_read_once_for_two_sets() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_application(&peers, &me, vec![entry("chess", "Chess")]);
        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        assert_eq!(l.apps.len(), 1, "listed once per app, not once per set: {:?}", l.apps);
    }

    /// ⚠ **The publisher travels with the app, not with the set.** Two
    /// publishers, each with its own §2 catalog: the row carries the one whose
    /// catalog listed it, which is whose tree the bytes are in.
    #[tokio::test]
    async fn the_publisher_travels_with_the_app() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = Peers::new_direct().primary_peer_id().to_string();
        seed_application(&peers, &me, vec![entry("chess", "Chess")]);
        // Held in MY tree, at the publisher's paths — as the comment below reads it. (Seeded into `other`'s
        // tree, which this `Peers` does not route, the content was dropped with a warning: `B-165` made that
        // an error.)
        seed_application_held_by(&peers, &me, &other, vec![entry("weather", "Weather")]);

        // Two sets, two different publishers — the arrangement the module doc
        // names (and `app_sources` emits one row per set per publisher).
        let srcs = vec![
            SetOrigin { set: paths::GAMES_SET, apps_peer: me.clone(), origin: None },
            SetOrigin {
                set: paths::APPS_SET,
                apps_peer: other.clone(),
                origin: Some("https://weather.example".into()),
            },
        ];
        // ⚠ The second publisher's catalog is in THEIR tree in this fixture;
        // read it as the profile would (foreign entities cached at their own
        // paths in my tree) by reading with `me` as the reader.
        let l = read_launcher(&peers.folder_peer(&me), &srcs);
        let chess = l.find("chess").expect("ours is listed");
        assert_eq!(chess.publisher, me);
        assert!(chess.origin.is_none());
    }

    /// ⛔ **An unreadable §2 entry costs that entry and is NAMED** — `B-69`'s
    /// rule, carried to the surface the launcher renders from.
    #[tokio::test]
    async fn an_unreadable_entry_costs_one_app_and_says_which() {
        use entity_ecf::Value;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_application(&peers, &me, vec![entry("chess", "Chess")]);

        // Re-write the catalog with one good entry and one whose `release` is
        // not a hash — the shape a publisher's build emits on a null.
        let good = ApplicationCatalog::from_entity(
            &peers.get_entity(&me, &catalog::catalog_path(&me)).unwrap(),
        )
        .unwrap();
        let mut entries: Vec<Value> = good
            .entries
            .iter()
            .map(|e| {
                Value::Map(vec![
                    (Value::Text("id".into()), entity_ecf::text(&e.id)),
                    (Value::Text("release".into()), Value::Bytes(e.release.to_bytes())),
                ])
            })
            .collect();
        entries.push(Value::Map(vec![
            (Value::Text("id".into()), entity_ecf::text("broken")),
            (Value::Text("release".into()), entity_ecf::text("not-a-hash")),
        ]));
        let data = entity_ecf::to_ecf(&Value::Map(vec![
            (
                Value::Text("content_namespace".into()),
                entity_ecf::text(format!("/{me}/system/content")),
            ),
            (Value::Text("entries".into()), Value::Array(entries)),
        ]));
        peers.seed_write(
            &me,
            catalog::catalog_path(&me),
            entity_entity::Entity::new(catalog::APP_APPLICATION_CATALOG_TYPE, data).unwrap(),
        );

        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        assert_eq!(l.apps.len(), 1, "the readable entry still renders");
        assert!(
            matches!(
                &l.notes[..],
                [LauncherNote::Unreadable { id: Some(id), why: EntryError::ReleaseNotAHash, .. }]
                    if id == "broken"
            ),
            "{:?}",
            l.notes
        );
        assert!(l.notes[0].to_string().contains("broken"));
    }

    /// Nothing held is the empty launcher, not a panic and not a default app.
    #[tokio::test]
    async fn an_empty_profile_lists_nothing() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let l = read_launcher(&peers.folder_peer(&me), &sources(&me));
        assert!(l.apps.is_empty() && l.notes.is_empty());
        assert!(l.find("apps/anything").is_none());
        assert!(l.find("").is_none());
    }
}
