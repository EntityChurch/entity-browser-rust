//! **One app, as a person digs into it** — `B-77`(2), ladder increment 3 of
//! `DESIGN-2026-11-05-b` §7.
//!
//! ## What this answers, in the operator's own words
//!
//! > *"It's clunky, it's hard to track … it's not clear how to actually dig
//! > into it or control it. Right now we have this special screen for saves. So
//! > it seems like we want something like that for the apps too."*
//!
//! The grid answers *what can I open*. Nothing answered *what IS this, and
//! where did it come from* — §3's facts 3–6 had no home, which is precisely why
//! the design doc's display rule puts them here and not on the card:
//!
//! > *"Most people just want the software, they don't really care as much where
//! > it came from. But where it came from may be relevant too."*
//!
//! ⇒ **facts 1–2 on the card, 3–6 in this view.** A provenance chip per tile is
//! the implementation that rule rules out.
//!
//! ## ⭐ Why this is pure, and native
//!
//! Every sentence a person reads here is composed in this module and gated by
//! `make test` on the native target. The renderer (`crate::shell::dom::app_detail`) is
//! wasm-only, so a value decided there is a value **no gate reads** — `AP79`'s
//! shape, and the same reason `apps::sources::PublisherLine::text` lives beside
//! its decision rather than in the DOM.
//!
//! ## ⛔⛔ The finding this module was written on: a disclosure surface must say
//! what was **granted**, not what was **declared**
//!
//! The deployed catalog shape cannot declare `wasm` or `worker` (§5.1 has no
//! words for them there), so the host *widens* it at the call site —
//! [`Requires::legacy_catalog_cutover`](crate::domain::apps::app_reach::Requires::legacy_catalog_cutover),
//! the one dated exception to R5 in this crate. A detail view that printed
//! `entry.requires` would therefore tell a person *"nothing beyond plain
//! scripts"* about an app the host is about to hand `'wasm-unsafe-eval'` to —
//! true about the publisher's declaration and false about this profile.
//!
//! ⇒ [`detail_of`] shows the **granted** set on the deployed arm, through the
//! same function the player uses, so the two cannot disagree. ⚠ On the §2 arm
//! they are the same value by construction (R5), and when a consent surface
//! lands (`B-58`, §2.5's `granted`) this is the field it reads.

use crate::domain::apps::app_reach::{Reach, Requires};
use crate::domain::apps::launcher::{AppPin, LauncherApp};
use crate::domain::apps::release::PayloadKind;
use crate::domain::apps::sources::{display_fingerprint, publisher_line, AppRoute, PublisherLine};
use crate::domain::apps::view::ReleaseView;

/// One line of the detail view: a label, the sentence a person reads, and a
/// stable word for a gate.
///
/// ⚠ **`word` is never the label and never translated** — the same job
/// [`PublisherLine::word`] and `publication_probe::Publishes::word` do: a
/// browser gate asserts on it, and the sentence beside it is in thirty locales.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailFact {
    /// i18n key of the label. A key, not a string, so the renderer resolves it
    /// in the caller's locale and this module stays free of a locale.
    pub label: &'static str,
    /// Already localized — see the module doc on why the composition is here.
    pub value: String,
    /// Stable, machine-shaped, one per answer. A new arm cannot quietly reuse
    /// another's word.
    pub word: &'static str,
}

impl DetailFact {
    fn t(label: &'static str, word: &'static str, key: &str) -> Self {
        Self { label, value: crate::i18n::t(key, &[]), word }
    }

    fn raw(label: &'static str, word: &'static str, value: String) -> Self {
        Self { label, value, word }
    }
}

/// Everything the detail view draws, in three groups.
///
/// Three rather than one list, because the three questions a person is actually
/// asking are different questions — *what is this* · *where did it come from* ·
/// *what did it ask for* — and a flat table of eleven rows is the surface the
/// operator already called clunky one level up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDetail {
    pub name: String,
    /// `{set}/{id}` — the identity, where a person can read it. ⭐ Half of the
    /// operator's *"secondary namespace of an app ID that could have a
    /// conflict"*; the other half is the publisher row, because R1 makes two
    /// publishers' `chess` **different apps** and the id alone cannot say
    /// which one you are looking at.
    pub subtitle: String,
    pub description: String,
    /// `{set}/{id}@{publisher}` — what the Open button emits
    /// ([`LauncherApp::selection_key`]).
    pub selection: String,
    /// *What this is* — version, kind, saved state.
    pub what: Vec<DetailFact>,
    /// *Where it came from* — publisher, origin, route, release, attribution.
    pub whence: Vec<DetailFact>,
    /// *What it asked for* — code capabilities and network.
    pub asked: Vec<DetailFact>,
}

/// What the window resolved for one app.
///
/// ⚠ **`release` is `None` for two different reasons and the shape tells them
/// apart** (`AP40`): the deployed arm has no release at all
/// ([`AppPin::Deployed`]), and a §2 app whose release is not fetched yet has one
/// it cannot read. [`AppPin::shape`] is what separates them, so this stays one
/// `Option` instead of a third state nobody sets.
pub struct DetailInput<'a> {
    pub app: &'a LauncherApp,
    /// This profile's peer id — decides [`PublisherLine::Mine`].
    pub me: &'a str,
    /// How this publisher got into reach ([`AppRoute`]).
    pub route: AppRoute,
    /// The release this app pins, when it is held.
    pub release: Option<&'a ReleaseView>,
}

/// Build the whole view. **Pure**, and every arm is reachable from a native
/// test.
pub fn detail_of(input: &DetailInput) -> AppDetail {
    let app = input.app;
    AppDetail {
        name: app.name.clone(),
        // ⚠ `{set}/{id}` and **not** the publisher: the fingerprint is the
        // *publisher* row's answer one card down, and the first draft printed
        // it in both places — measured in a browser, where the detail view
        // read `… · publisher 3f2a` over a Publisher row saying the same
        // thing. Two rows for one fact is the shape this whole view exists to
        // get away from.
        subtitle: format!("{}/{}", app.set, app.id),
        description: app.description.clone(),
        selection: app.selection_key(),
        what: what_facts(input),
        whence: whence_facts(input),
        asked: asked_facts(input),
    }
}

/// *What this is.*
fn what_facts(input: &DetailInput) -> Vec<DetailFact> {
    let mut out = Vec::new();

    // Version. ⛔ The deployed catalog entry has no version field at all —
    // which is why a republish under that shape emits byte-identical bytes and
    // stranded every returning profile (`deployed_runnable`'s own note). So
    // *"not declared"* here is a fact about the shape, not a missing read.
    out.push(match input.release {
        Some(r) => DetailFact::raw("apps.f_version", "version", r.release.version.clone()),
        None => DetailFact::t("apps.f_version", "version-none", "apps.v_unknown"),
    });

    // Kind. R4: a payload this host holds and does not run is still listed and
    // still has a detail view, and this row is where that is said.
    out.push(match (input.release, &input.app.pin) {
        (Some(r), _) => match &r.release.payload_kind {
            PayloadKind::WebDocument => {
                DetailFact::t("apps.f_kind", "kind-web", "apps.v_kind_web")
            }
            PayloadKind::EntityPeer => {
                DetailFact::t("apps.f_kind", "kind-peer", "apps.v_kind_peer")
            }
            // A kind minted after this surface was written: say the publisher's
            // own word rather than *"unknown"*, which would read as an error.
            other => DetailFact::raw("apps.f_kind", "kind-other", other.as_str().to_string()),
        },
        (None, AppPin::Deployed(entry, _)) => {
            if crate::domain::apps::paths::is_l5_app(entry.app_type.as_deref()) {
                DetailFact::t("apps.f_kind", "kind-peer", "apps.v_kind_peer")
            } else {
                DetailFact::t("apps.f_kind", "kind-web", "apps.v_kind_web")
            }
        }
        // A §2 app whose release is not here: the catalog entry says nothing
        // about the payload (§2.4 carries display copies and a hash — R3).
        (None, AppPin::Release(_)) => DetailFact::t("apps.f_kind", "kind-none", "apps.v_not_held"),
    });

    // Saved state — the one thing in this view that is the PERSON's bytes (R8),
    // which is why it links to the panel that manages them.
    let saves = match (input.release, &input.app.pin) {
        (Some(r), _) => Some(r.release.saves_format.is_some()),
        (None, AppPin::Deployed(entry, _)) => Some(entry.saves),
        (None, AppPin::Release(_)) => None,
    };
    out.push(match saves {
        Some(true) => DetailFact::t("apps.f_saves", "saves-yes", "apps.v_saves_yes"),
        Some(false) => DetailFact::t("apps.f_saves", "saves-no", "apps.v_saves_no"),
        None => DetailFact::t("apps.f_saves", "saves-none", "apps.v_not_held"),
    });

    out
}

/// *Where it came from* — §3's facts 2, 3, 4 and 6, which had no home before
/// this view existed.
/// A release hash as a person compares it (`A-129`): the first 16 hex of the
/// **digest**, without the format code. Never a key and never the check.
fn shown_release(hash: &entity_hash::Hash) -> String {
    hash.digest().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn whence_facts(input: &DetailInput) -> Vec<DetailFact> {
    let app = input.app;

    // ⭐ **WHO, by something the publisher does not assert** (R15) — and
    // deliberately *not* the card's `from {host}` line: the host is the next
    // row's answer, and a detail view that says *"from localhost:8456"* beside
    // *"Origin: localhost:8456"* has two rows and one fact. Measured in a
    // browser on the four-publisher federation, where every publisher is served
    // from one host and every row therefore read the same.
    let mut out = vec![match publisher_line(&app.publisher, app.origin.as_deref(), input.me) {
        PublisherLine::Mine => {
            DetailFact::t("apps.f_publisher", "publisher-mine", "apps.pub_mine")
        }
        _ => DetailFact::raw(
            "apps.f_publisher",
            "publisher-fp",
            crate::i18n::t("apps.pub_fp", &[("fp", &display_fingerprint(&app.publisher))]),
        ),
    }];

    // The host, when there is one. ⛔ Omitted rather than filled with *"your own
    // tree"*: the route row below already says that, and two rows saying one
    // fact is how a surface starts to read as if it had more to tell.
    if let Some(host) = app
        .origin
        .as_deref()
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .and_then(crate::domain::content_site::origins::origin_host)
    {
        // ⚠ **`origin-host`, not `origin`** — the publisher row above already
        // carries `PublisherLine`'s own word, one arm of which IS `origin`, and
        // two facts answering to one word is a gate that cannot tell them
        // apart. Caught by
        // [`no_two_facts_in_a_group_share_a_word`](tests) on the first run.
        out.push(DetailFact::raw("apps.f_origin", "origin-host", host));
    }

    // ⭐ **How it got here** — the field §2's F3/F4 found missing everywhere.
    out.push(DetailFact::raw("apps.f_route", input.route.word(), input.route.text()));

    // The release, which is also the hash an update has to descend from
    // (§2.5). ⚠ Truncated for a person to compare by eye and NEVER a key.
    //
    // The width is ruled (`APP-CONVENTION-APPLICATION` DRAFT 7 Am. 2, `A-129`):
    // **64 bits, the first 16 hex of the digest after the format code**, the
    // same at every host. Whether a held release IS the pinned one is decided
    // on the full hash, never on this prefix. ⚠ `Hash::to_hex` is the wire
    // form and starts with the format code (`00`), so its first 12 were 40
    // bits of digest, not the 48 the old comment here claimed.
    out.push(match (input.release, &app.pin) {
        (Some(r), _) => DetailFact::raw(
            "apps.f_release",
            "release",
            shown_release(&r.hash),
        ),
        (None, AppPin::Release(h)) => DetailFact::raw(
            "apps.f_release",
            "release-not-held",
            format!(
                "{} \u{2014} {}",
                shown_release(h),
                crate::i18n::t("apps.v_not_held", &[]),
            ),
        ),
        // ⏳ The deployed shape pins nothing, which is `AP30`'s cache shape and
        // the whole reason §2 exists. Said plainly rather than left blank.
        (None, AppPin::Deployed(..)) => {
            DetailFact::t("apps.f_release", "release-unpinned", "apps.v_not_pinned")
        }
    });

    // R13, as a fact rather than a gate. A listable-only release is the
    // ORDINARY state for our own mint today (nothing signs it yet), so this
    // must not read as an alarm.
    out.push(match input.release {
        Some(r) if r.disposition.may_present_as_the_publishers() => {
            DetailFact::t("apps.f_attribution", "attributed", "apps.v_attributed")
        }
        Some(_) => DetailFact::t("apps.f_attribution", "unattributed", "apps.v_unattributed"),
        None => DetailFact::t("apps.f_attribution", "attribution-none", "apps.v_unknown"),
    });

    out
}

/// *What it asked for* — the two axes the frame's policy is derived from, shown
/// as **granted** (see the module doc).
fn asked_facts(input: &DetailInput) -> Vec<DetailFact> {
    let (requires, reach): (Option<Requires>, Option<Reach>) = match (input.release, &input.app.pin)
    {
        (Some(r), _) => (
            // R4/APP-12: a word we do not know is not a capability list, it is
            // a refusal to run. `Err` is the honest answer here.
            r.requires.clone().ok(),
            Some(r.declared_reach().clone()),
        ),
        // ⛔⛔ The granted set, not the declared one — the module doc's finding,
        // and `AP81` in one line. ⭐ Since `B-82` the two are **equal for 49 of
        // 55 apps**, because the publisher now declares what this host used to
        // widen; the surface did not change, the grant narrowed under it. The
        // gap it still reports is a catalog that cannot speak the words
        // (`CatalogVocabulary::PreCodeCapabilities`), which is the only case
        // left where a person is granted more than anybody declared.
        (None, AppPin::Deployed(entry, vocabulary)) => (
            Some(entry.requires.granted_for_deployed(*vocabulary)),
            Some(entry.reach.clone()),
        ),
        (None, AppPin::Release(_)) => (None, None),
    };

    let mut out = Vec::new();
    out.push(match (requires, input.release.map(|r| r.requires.is_err())) {
        (Some(req), _) if req.is_plain() => {
            DetailFact::t("apps.f_requires", "requires-plain", "apps.v_requires_plain")
        }
        (Some(req), _) => DetailFact::raw(
            "apps.f_requires",
            "requires-declared",
            // ⚠ The §5.1 words themselves (`eval`/`wasm`/`worker`) — a
            // convention vocabulary, deliberately untranslated, exactly as the
            // fingerprint is.
            req.to_entries().join(" \u{b7} "),
        ),
        // The release declared a word this host has no meaning for: it will not
        // run, and the person should hear that here rather than at the player.
        (None, Some(true)) => {
            DetailFact::t("apps.f_requires", "requires-unknown", "apps.v_requires_unknown")
        }
        (None, _) => DetailFact::t("apps.f_requires", "requires-none", "apps.v_not_held"),
    });

    out.push(match reach {
        Some(r) if r.is_offline() => {
            DetailFact::t("apps.f_network", "net-none", "apps.v_net_none")
        }
        // `Any` first: a reach that names `any` in one kind and a list in
        // another is still *any origin* for that kind, and listing the others
        // would under-report it.
        Some(r) if r.names_any() => DetailFact::t("apps.f_network", "net-any", "apps.v_net_any"),
        Some(r) => DetailFact::raw(
            "apps.f_network",
            "net-listed",
            r.listed_origins().join(" \u{b7} "),
        ),
        None => DetailFact::t("apps.f_network", "net-none-held", "apps.v_not_held"),
    });

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::app_reach::Origins;
    use crate::domain::apps::format::AppEntry;
    use entity_hash::Hash;

    const ME: &str = "2KMine";
    const THEM: &str = "2KThem";

    /// A deployed app from a catalog that **cannot** say `wasm`/`worker` — the
    /// pre-`AP-16` arm, where the host grants more than anybody declared and
    /// this surface's whole reason for existing still applies.
    fn deployed(entry: AppEntry) -> LauncherApp {
        deployed_from(entry, crate::domain::apps::app_reach::CatalogVocabulary::PreCodeCapabilities)
    }

    /// A deployed app from a catalog that **does** declare them — the normal
    /// case since 2026-11-04, where granted and declared are the same value.
    fn deployed_declaring(entry: AppEntry) -> LauncherApp {
        deployed_from(entry, crate::domain::apps::app_reach::CatalogVocabulary::DeclaresCodeCapabilities)
    }

    fn deployed_from(
        entry: AppEntry,
        vocabulary: crate::domain::apps::app_reach::CatalogVocabulary,
    ) -> LauncherApp {
        LauncherApp {
            set: crate::domain::apps::paths::APPS_SET,
            id: entry.id.clone(),
            publisher: THEM.into(),
            origin: Some("https://acme.example".into()),
            name: entry.name.clone(),
            description: entry.description.clone(),
            glyph: None,
            icon: None,
            category: None,
            tags: Vec::new(),
            pin: AppPin::Deployed(Box::new(entry), vocabulary),
        }
    }

    fn facts(group: &[DetailFact], label: &str) -> Vec<(String, String)> {
        group
            .iter()
            .filter(|f| f.label == label)
            .map(|f| (f.word.to_string(), f.value.clone()))
            .collect()
    }

    fn word(group: &[DetailFact], label: &str) -> String {
        facts(group, label).first().map(|(w, _)| w.clone()).unwrap_or_default()
    }

    /// ⛔⛔ **The finding this module was written on.** A deployed app that
    /// declares nothing is GRANTED `wasm` + `worker` by the cutover, and the
    /// surface says so — printing the publisher's declaration here would tell a
    /// person *"nothing beyond plain scripts"* about a frame that is about to
    /// get `'wasm-unsafe-eval'`.
    #[test]
    fn the_deployed_arm_shows_what_the_host_grants_not_what_the_publisher_declared() {
        let app = deployed(AppEntry {
            id: "calculator".into(),
            name: "Calculator".into(),
            requires: Requires::NONE,
            ..Default::default()
        });
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        let (w, value) = facts(&d.asked, "apps.f_requires").remove(0);
        assert_eq!(w, "requires-declared", "the cutover widening is not 'plain'");
        assert!(value.contains("wasm"), "{value}");
        assert!(value.contains("worker"), "{value}");
        // …and the same value the player is built from, so the two cannot drift.
        assert_eq!(
            value,
            Requires::NONE
                .granted_for_deployed(crate::domain::apps::app_reach::CatalogVocabulary::PreCodeCapabilities)
                .to_entries()
                .join(" \u{b7} "),
        );
    }

    /// ⭐⭐ **`B-82`, on the surface a person reads.** Once the publisher
    /// declares, the gap this module was written to report **closes**: an app
    /// that asked for nothing is shown *nothing beyond plain scripts* because
    /// that is now also what it is granted.
    ///
    /// ⛔ The pair with the test above is the point. Same entry, same surface,
    /// **different catalog** — and the surface tells the truth in both cases,
    /// which is what `AP81` asks for and what a hard-coded *"deployed means
    /// widened"* could not do.
    #[test]
    fn a_declaring_catalog_closes_the_gap_between_granted_and_declared() {
        let app = deployed_declaring(AppEntry {
            id: "calculator".into(),
            name: "Calculator".into(),
            requires: Requires::NONE,
            ..Default::default()
        });
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        assert_eq!(
            word(&d.asked, "apps.f_requires"),
            "requires-plain",
            "an app that declared nothing is still being shown the widening"
        );

        // …and one that DID declare is shown exactly what it declared, with no
        // extra word added by the host.
        let vm = deployed_declaring(AppEntry {
            id: "alpine".into(),
            name: "Alpine".into(),
            requires: Requires { eval: false, wasm: true, worker: true },
            ..Default::default()
        });
        let d = detail_of(&DetailInput {
            app: &vm,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        let (w, value) = facts(&d.asked, "apps.f_requires").remove(0);
        assert_eq!(w, "requires-declared");
        assert_eq!(value, "wasm \u{b7} worker", "the host added or dropped a word");
    }

    /// The deployed shape **pins nothing** and carries no version — both said
    /// as facts about the shape rather than left blank.
    #[test]
    fn the_deployed_shape_says_it_pins_nothing_and_declares_no_version() {
        let app = deployed(AppEntry { id: "war".into(), name: "War".into(), ..Default::default() });
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        assert_eq!(word(&d.whence, "apps.f_release"), "release-unpinned");
        assert_eq!(word(&d.what, "apps.f_version"), "version-none");
        // R13 cannot be answered without a release, and it says that rather
        // than reporting "not verified" about a shape that has no signature.
        assert_eq!(word(&d.whence, "apps.f_attribution"), "attribution-none");
    }

    /// ⭐ **The route is the field §3's fact 4 had nowhere to live**, and all
    /// four arms reach the surface.
    #[test]
    fn every_route_reaches_the_surface_with_its_own_word() {
        let app = deployed(AppEntry { id: "war".into(), ..Default::default() });
        for route in [AppRoute::Mine, AppRoute::Deployment, AppRoute::Person, AppRoute::NoRoute] {
            let d = detail_of(&DetailInput { app: &app, me: ME, route, release: None });
            assert_eq!(word(&d.whence, "apps.f_route"), route.word());
            let (_, value) = facts(&d.whence, "apps.f_route").remove(0);
            assert!(!value.is_empty(), "{route:?} has no sentence");
        }
    }

    /// The host we fetched from is a row; our own tree is **not** — the route
    /// row already says it, and two rows for one fact is the shape the operator
    /// called clunky.
    #[test]
    fn an_origin_is_a_row_and_our_own_tree_is_not() {
        let app = deployed(AppEntry { id: "war".into(), ..Default::default() });
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        assert_eq!(facts(&d.whence, "apps.f_origin").len(), 1);

        let mine = LauncherApp { publisher: ME.into(), origin: None, ..app.clone() };
        let d = detail_of(&DetailInput {
            app: &mine,
            me: ME,
            route: AppRoute::Mine,
            release: None,
        });
        assert!(facts(&d.whence, "apps.f_origin").is_empty());
        // …and the publisher row says *published here* rather than naming a
        // host we did not fetch from.
        assert_eq!(word(&d.whence, "apps.f_publisher"), "publisher-mine");
    }

    /// A §2 app whose release is not fetched yet is **not** an app with no
    /// declarations: every row that would have come off the release says *not
    /// here yet*, and the release row still carries the hash that is missing so
    /// a person can match it against a publisher's catalog.
    #[test]
    fn a_release_that_is_not_held_says_so_in_every_row_it_would_have_filled() {
        let hash = Hash::compute(crate::domain::apps::release::APP_RELEASE_TYPE, b"absent");
        let app = LauncherApp {
            set: crate::domain::apps::paths::APPS_SET,
            id: "sfx-lab".into(),
            publisher: THEM.into(),
            origin: None,
            name: "SFX Lab".into(),
            description: String::new(),
            glyph: None,
            icon: None,
            category: None,
            tags: Vec::new(),
            pin: AppPin::Release(hash),
        };
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::NoRoute,
            release: None,
        });
        assert_eq!(word(&d.what, "apps.f_version"), "version-none");
        assert_eq!(word(&d.what, "apps.f_kind"), "kind-none");
        assert_eq!(word(&d.whence, "apps.f_release"), "release-not-held");
        let (_, value) = facts(&d.whence, "apps.f_release").remove(0);
        assert!(value.contains(&shown_release(&hash)), "{value}");
        assert_eq!(shown_release(&hash).len(), 16, "64 bits (A-129)");
        assert!(
            hash.to_hex().starts_with("00") && !value.contains(&hash.to_hex()[..16]),
            "the prefix is the digest's, not the wire form's with its format code: {value}"
        );
        assert_eq!(word(&d.asked, "apps.f_requires"), "requires-none");
        assert_eq!(word(&d.asked, "apps.f_network"), "net-none-held");
    }

    /// ⭐ **The identity is visible** — the operator's *"a secondary namespace
    /// of an app ID that could have a conflict"*. Two publishers' `calculator`
    /// are different apps (R1) and this line is where a person can see which
    /// one they are looking at.
    #[test]
    fn two_publishers_same_id_read_as_two_different_apps() {
        let a = deployed(AppEntry { id: "calculator".into(), ..Default::default() });
        let b = LauncherApp { publisher: "2KOther".into(), ..a.clone() };
        let one = detail_of(&DetailInput {
            app: &a,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        let two = detail_of(&DetailInput {
            app: &b,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        // ⭐ The ids are identical — R1's whole point — so what tells them
        // apart is the publisher row's fingerprint and the selection key.
        assert_eq!(one.subtitle, two.subtitle);
        assert!(one.subtitle.contains("calculator"));
        let (_, fp_one) = facts(&one.whence, "apps.f_publisher").remove(0);
        let (_, fp_two) = facts(&two.whence, "apps.f_publisher").remove(0);
        assert_ne!(fp_one, fp_two, "the fingerprint tells two publishers apart (R15)");
        assert_ne!(one.selection, two.selection, "and so does what Open emits");
    }

    /// `any` in one kind and a list in another is **any**, not the list — the
    /// under-report a naive `listed_origins()` would print.
    #[test]
    fn a_reach_that_names_any_anywhere_reads_as_any() {
        let app = deployed(AppEntry {
            id: "weather".into(),
            reach: Reach {
                connect: Some(Origins::Listed(vec!["https://api.example".into()])),
                image: Some(Origins::Any),
                ..Reach::DENY
            },
            ..Default::default()
        });
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        assert_eq!(word(&d.asked, "apps.f_network"), "net-any");
    }

    /// Every fact carries a **distinct** word within its group. A duplicated
    /// word is a gate that cannot tell two answers apart — the failure
    /// `PublisherLine::word` exists to prevent, one surface over.
    #[test]
    fn no_two_facts_in_a_group_share_a_word() {
        let app = deployed(AppEntry { id: "war".into(), ..Default::default() });
        let d = detail_of(&DetailInput {
            app: &app,
            me: ME,
            route: AppRoute::Deployment,
            release: None,
        });
        for group in [&d.what, &d.whence, &d.asked] {
            let mut words: Vec<&str> = group.iter().map(|f| f.word).collect();
            words.sort_unstable();
            let before = words.len();
            words.dedup();
            assert_eq!(words.len(), before, "a word is used twice: {words:?}");
            // …and every label resolves to a real catalog entry, so a renamed
            // key cannot ship as a literal `apps.f_whatever` on screen.
            for f in group {
                assert!(
                    crate::i18n::EN.iter().any(|(k, _)| *k == f.label),
                    "{} is not in the catalog",
                    f.label
                );
            }
        }
    }
}
