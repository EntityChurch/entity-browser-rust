//! **What the launcher shows, read off either shape** — `B-62` increment 6b,
//! second half, and the first step in this arc a person can see.
//!
//! [`crate::apps::view`] reads *one app a person already picked*. This module
//! answers the question in front of it: **which apps are there at all**, over a
//! profile that may hold the deployed `app/app-catalog` per set
//! ([`crate::apps::format`]), §2.4's one catalog per publisher
//! ([`crate::apps::catalog`]), or — for the whole of the cutover — **both**.
//!
//! ⚠ Deliberately pure and native-gated: no DOM, no fetch, no spawn. The window
//! sequences it (`crate::views::games`); every decision about *what the list is*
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
//! ## ⛔⛔ The set is NOT expressible in the §2 shape — and it is load-bearing twice
//!
//! §8's migration table has a row *"sets `games`/`apps` as path segments"* whose
//! right-hand column is **empty**, and nothing noticed until a reader needed it:
//!
//! - the publisher's `type` (`canvas-game` · `tool` · `calendar`) is what
//!   [`crate::apps::paths::set_for_type`] splits on, and §8 sends `type` to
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
//! ## What this module does NOT decide
//!
//! Whether an app can run (that is [`crate::apps::view`] and R4), what is
//! granted (§2.5, unbuilt), or what to fetch (the window's, because a fetch is
//! a spawn). ⚠ And **no payload bytes reach this model** — a launcher that
//! resolved payloads to list apps would reassemble every app on every open.

use entity_hash::Hash;

use crate::apps::catalog::{self, AppCatalog as ApplicationCatalog, CatalogEntry, EntryError};
use crate::apps::format::{AppCatalog as DeployedCatalog, AppEntry};
use crate::apps::paths;
use crate::peers::Peers;

/// Where one set's apps are published from — the window's half of the read,
/// passed in so this module stays free of origin resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetOrigin {
    pub set: &'static str,
    /// The publisher this set resolved to (`crate::views::games::app_source`).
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
    Deployed(Box<AppEntry>),
    /// §2.4: the **authoritative** release hash (R3). Nothing else from the
    /// catalog entry decides anything — the display copies here are display
    /// copies, and `crate::apps::view::read_app` reads the declarations off the
    /// release this names.
    Release(Hash),
}

impl AppPin {
    /// The release hash, for the §2 arm. `None` on the deployed shape, which is
    /// the fact that makes a returning profile's app code unverifiable.
    pub fn release(&self) -> Option<Hash> {
        match self {
            Self::Deployed(_) => None,
            Self::Release(h) => Some(*h),
        }
    }

    /// Which shape this app was read from, for the surface and the gates.
    pub fn shape(&self) -> Shape {
        match self {
            Self::Deployed(_) => Shape::Deployed,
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
    pub pin: AppPin,
}

impl LauncherApp {
    /// `"{set}/{id}"` — the window's selection vocabulary, and the key its
    /// view-state persists.
    pub fn key(&self) -> String {
        format!("{}/{}", self.set, self.id)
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
    /// Two listings describe the same `{set}/{id}` and this one lost. The
    /// winner's shape is named so *"why is this app's old icon showing"* has an
    /// answer.
    Shadowed { set: &'static str, id: String, loser: Shape, winner: Shape },
}

impl std::fmt::Display for LauncherNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable { publisher, id, why } => match id {
                Some(id) => write!(f, "{publisher}'s catalog entry {id:?} could not be read: {why}"),
                None => write!(f, "an entry in {publisher}'s catalog could not be read: {why}"),
            },
            Self::Shadowed { set, id, loser, winner } => write!(
                f,
                "{set}/{id} is listed in both shapes; the {winner:?} listing is used and the \
                 {loser:?} one is not"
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
    /// The app a `"{set}/{id}"` selection names, or `None` for the grid.
    ///
    /// Accepts the **bare id** written by the pre-merge Games / Apps windows
    /// too, resolving its set in [`paths::APP_SETS`] order — the same two forms
    /// `crate::views::games::parse_selection` has always taken.
    pub fn find(&self, selection: &str) -> Option<&LauncherApp> {
        let (want_set, want_id) = match selection.split_once('/') {
            Some((s, i)) if !i.is_empty() => (s, i),
            _ if !selection.is_empty() => ("", selection),
            _ => return None,
        };
        self.apps
            .iter()
            .find(|a| a.id == want_id && (want_set.is_empty() || a.set == want_set))
    }

    /// Whether any app came off the §2 shape — what a surface uses to say which
    /// convention this deployment is on, and what the gates assert.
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
pub fn set_for_release(peers: &Peers, me: &str, publisher: &str, id: &str) -> &'static str {
    for set in paths::APP_SETS {
        let Some(entity) = peers.get_entity(me, &paths::catalog_path(publisher, set)) else {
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
pub fn read_launcher(peers: &Peers, me: &str, sources: &[SetOrigin]) -> Launcher {
    let mut out: Vec<LauncherApp> = Vec::new();
    let mut notes: Vec<LauncherNote> = Vec::new();

    // ── §2.4, per publisher ────────────────────────────────────────────────
    let mut done: Vec<&str> = Vec::new();
    for src in sources {
        if done.contains(&src.apps_peer.as_str()) {
            continue;
        }
        done.push(&src.apps_peer);
        let Some(entity) = peers.get_entity(me, &catalog::catalog_path(&src.apps_peer)) else {
            continue;
        };
        // ⏳ The dual read dispatches on the entity TYPE and never sniffs
        // fields (`A-106`). A legacy entity at the §2 path is not a §2 catalog
        // and is not read as one here; the deployed arm below reads the
        // deployed path.
        let Ok(cat) = ApplicationCatalog::from_entity(&entity) else {
            continue;
        };
        for d in &cat.dropped {
            notes.push(LauncherNote::Unreadable {
                publisher: src.apps_peer.clone(),
                id: d.id.clone(),
                why: d.why.clone(),
            });
        }
        for entry in &cat.entries {
            out.push(application_app(peers, me, &src.apps_peer, src.origin.clone(), entry));
        }
    }

    // ── the deployed shape, per set ────────────────────────────────────────
    for src in sources {
        let Some(entity) = peers.get_entity(me, &paths::catalog_path(&src.apps_peer, src.set))
        else {
            continue;
        };
        for entry in DeployedCatalog::from_entity(&entity).entries {
            // ⭐ The new shape wins — see the module doc.
            if let Some(won) = out.iter().find(|a| a.set == src.set && a.id == entry.id) {
                notes.push(LauncherNote::Shadowed {
                    set: src.set,
                    id: entry.id.clone(),
                    loser: Shape::Deployed,
                    winner: won.pin.shape(),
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
                pin: AppPin::Deployed(Box::new(entry)),
            });
        }
    }

    // Set order, then each catalog's own order within a set — `push` order is
    // already the catalog's, so this only has to be stable.
    out.sort_by_key(|a| paths::APP_SETS.iter().position(|s| *s == a.set).unwrap_or(usize::MAX));
    Launcher { apps: out, notes }
}

/// One §2.4 entry as a launcher row. ⚠ **Display copies only** (§2.4: *"so a
/// launcher renders without fetching every release"*), and `A-92`'s
/// `description` is why a card can be drawn at all without one.
fn application_app(
    peers: &Peers,
    me: &str,
    publisher: &str,
    origin: Option<String>,
    entry: &CatalogEntry,
) -> LauncherApp {
    LauncherApp {
        set: set_for_release(peers, me, publisher, &entry.id),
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
        pin: AppPin::Release(entry.release),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::format::{AppBundle, AppSize};
    use crate::apps::mint::{mint_set, SourceDeclarations};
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
        let catalog = DeployedCatalog { entries };
        for e in &catalog.entries {
            peers.seed_write(
                publisher,
                paths::bundle_path(publisher, set, &e.id),
                AppBundle::new("<!doctype html>").to_entity(),
            );
        }
        peers.seed_write(publisher, paths::catalog_path(publisher, set), catalog.to_entity());
    }

    /// Seed the §2 shape **through the minter**, so the reader cannot drift
    /// from the writer (`view.rs`'s rule).
    fn seed_application(peers: &Peers, publisher: &str, entries: Vec<AppEntry>) {
        let mut ing = crate::apps::ingest::IngestedApps::default();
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
        for e in crate::apps::mint::content_closure(&minted) {
            peers.seed_content(publisher, e);
        }
        for app in &minted {
            peers.seed_write(publisher, app.release_path(), app.entity.clone());
        }
        peers.seed_write(publisher, catalog::catalog_path(publisher), cat.to_entity());
    }

    fn sources(me: &str) -> Vec<SetOrigin> {
        paths::APP_SETS
            .iter()
            .map(|set| SetOrigin { set, apps_peer: me.to_string(), origin: None })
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

        let l = read_launcher(&peers, &me, &sources(&me));
        assert_eq!(l.apps.len(), 2);
        assert!(!l.reads_releases());
        assert_eq!(l.find("games/war").unwrap().name, "War");
        assert_eq!(l.find("war").unwrap().set, paths::GAMES_SET, "a bare id still resolves");
        // ⭐ The deployed arm carries the entry itself, because every runtime
        // declaration a legacy app has is on it.
        match &l.find("apps/calculator").unwrap().pin {
            AppPin::Deployed(e) => assert_eq!(e.size, Some(AppSize { width: Some(640), height: None })),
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

        let l = read_launcher(&peers, &me, &sources(&me));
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

        let l = read_launcher(&peers, &me, &sources(&me));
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
                    loser: Shape::Deployed,
                    winner: Shape::Application
                }] if *set == paths::APPS_SET && id == "calculator"
            ),
            "{:?}",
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

        let l = read_launcher(&peers, &me, &sources(&me));
        let war = l.find("games/war").expect("war is still a game");
        assert!(matches!(war.pin, AppPin::Release(_)), "and it runs off the release now");
        // ⚠ The one the deployed catalog never listed takes rule 2.
        assert_eq!(l.find("apps/calculator").expect("the new app is listed").set, paths::APPS_SET);
        assert_eq!(set_for_release(&peers, &me, &me, "nobody-listed-this"), paths::APPS_SET);
    }

    /// ⚠ **§2.4's catalog is per publisher, so it is read once even though two
    /// sets resolve to the same peer** — the duplicate-every-app bug.
    #[tokio::test]
    async fn one_publishers_catalog_is_read_once_for_two_sets() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_application(&peers, &me, vec![entry("chess", "Chess")]);
        let l = read_launcher(&peers, &me, &sources(&me));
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
        seed_application(&peers, &other, vec![entry("weather", "Weather")]);

        // Two sets, two different publishers — the arrangement the module doc
        // names (and `app_source` resolves per set).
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
        let l = read_launcher(&peers, &me, &srcs);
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
                entity_ecf::text(&format!("/{me}/system/content")),
            ),
            (Value::Text("entries".into()), Value::Array(entries)),
        ]));
        peers.seed_write(
            &me,
            catalog::catalog_path(&me),
            entity_entity::Entity::new(catalog::APP_APPLICATION_CATALOG_TYPE, data).unwrap(),
        );

        let l = read_launcher(&peers, &me, &sources(&me));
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
        let l = read_launcher(&peers, &me, &sources(&me));
        assert!(l.apps.is_empty() && l.notes.is_empty());
        assert!(l.find("apps/anything").is_none());
        assert!(l.find("").is_none());
    }
}
