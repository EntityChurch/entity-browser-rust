//! **What a fresh visitor's Apps list holds, per live domain, counted** (`B-282`), and the
//! `B-280` pre-ship check that every listed publisher's signed root binds its catalog.
//!
//! ## Why it is counted, and why it is the client's code
//!
//! The rollout check this replaces (V2, `ROUTING-2026-12-04-e-<coordination-tree>-…` §3) asked
//! *"only the publishers the deployment declares?"* in a private window. It passed on every
//! domain while a fresh billslab.com profile listed 90 entries for 43 apps: the right
//! publishers, each twice. So this one counts, and it counts **what the client would show**,
//! not what a script thinks the client does (`AP83`): the deployment document goes through
//! boot's own `adopt_deployment_origin`, the sources through `scoped_set_origins`, every
//! catalog through `foreign_cache::ensure_current` (the signed root first, `B-280`), and the
//! list through `read_launcher`.
//!
//! ⚠ **One step is restated:** the fetch order. The window asks §2.4's catalog first and a
//! publisher's per-set catalogs only when §2.4's is absent (`refresh_catalogs`); this does the
//! same in a loop of its own, because the window's is a spawn over a DOM.
//!
//! ## What it cannot tell you
//!
//! A fresh profile, from this host, now. A returning profile holds what it held (`B-281` is
//! what clears that), and a CDN can answer differently elsewhere. Every fetch is `curl`, from
//! inside the build container: the native side has no HTTPS client, and a probe should not
//! acquire one.
//!
//! Run: `make app-listing-check DOMAINS="entitychurch.org ecdeos.org …"`. Without
//! `APP_LISTING_DOMAINS` it skips loudly.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::adapters::entity::peers::Peers;
use crate::domain::apps::catalog::{self as application, AppCatalog as ApplicationCatalog};
use crate::domain::apps::format::AppCatalog as DeployedCatalog;
use crate::domain::apps::launcher::{read_launcher, LauncherNote};
use crate::domain::apps::paths;
use crate::domain::content_site::foreign_cache::{ensure_current, held_hash_at, Currency, ForeignArtifact};
use crate::domain::content_site::http_poll::{BinSource, Freshness, PollError};

/// A [`BinSource`] over `curl`. 404/410 is the origin choosing; anything else stays retryable,
/// as in every other source here.
struct Curl {
    scratch: PathBuf,
}

impl BinSource for Curl {
    fn get(
        &self,
        url: String,
        freshness: Freshness,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>> {
        let body = self.scratch.join("body");
        let mut cmd = std::process::Command::new("curl");
        cmd.args(["-sS", "-L", "--max-time", "30", "-o"]).arg(&body).args(["-w", "%{http_code}"]);
        if matches!(freshness, Freshness::Mutable) {
            cmd.args(["-H", "Cache-Control: no-cache"]);
        }
        let r = match cmd.arg(&url).output() {
            Err(e) => Err(PollError::Decode(format!("curl: {e}"))),
            Ok(out) => match String::from_utf8_lossy(&out.stdout).trim().parse::<u16>() {
                Ok(200) => std::fs::read(&body).map_err(|e| PollError::Decode(e.to_string())),
                Ok(s) if s == 404 || s == 410 => Err(PollError::NotFound(s)),
                Ok(s) => Err(PollError::Decode(format!("HTTP {s}"))),
                Err(_) => Err(PollError::Decode(String::from_utf8_lossy(&out.stderr).into_owned())),
            },
        };
        Box::pin(std::future::ready(r))
    }
}

fn outcome(c: &Currency) -> String {
    match c {
        Currency::Fetched(_) => "bound".into(),
        Currency::Unchanged => "bound (held)".into(),
        Currency::Unbound => "NOT BOUND".into(),
        Currency::NotKept(e) => format!("not kept: {e}"),
        Currency::Unavailable(o) => format!("unavailable: {o:?}"),
        Currency::NotLooked => "not looked".into(),
    }
}

/// What the publisher's signed root alone says about `what` — so a `bound` above is never a
/// pointer that answered after the root did not (`ensure_current` falls back to it).
async fn signed(src: &Curl, what: &ForeignArtifact, origin: &str) -> String {
    let Some(key) = what.signed_key() else { return "(not a signed kind)".into() };
    let Some(session) = crate::domain::content_site::session_cache::session_for(what.peer(), origin) else {
        return "(no key in the peer id)".into();
    };
    match session.resolve(src, &key).await {
        Ok(e) => format!("bound ({})", &e.content_hash.to_hex()[..12]),
        Err(crate::domain::content_site::signed_fetch::SignedFetchError::Absent) => "NOT BOUND".into(),
        Err(e) => format!("no answer ({e}) — the pointer decides"),
    }
}

/// One domain, as a fresh visitor sees it. Returns the lines to print and whether it is clean:
/// every publisher answered, and no `{set}/{id}` is listed twice by one publisher or claimed by
/// two.
async fn one_domain(domain: &str, src: &Curl) -> (Vec<String>, bool) {
    let base = format!("https://{domain}");
    let mut lines = vec![format!("== {domain}")];
    let doc = match src.get(format!("{base}/entity-deployment.json"), Freshness::Mutable).await {
        Ok(b) => crate::shell::deployment_config::DeploymentConfig::parse(&String::from_utf8_lossy(&b)),
        Err(e) => {
            lines.push(format!("   deployment document: {e:?}"));
            return (lines, false);
        }
    };
    let Some(doc) = doc else {
        lines.push("   deployment document: unreadable".into());
        return (lines, false);
    };

    let peers = Peers::new_direct();
    let me = peers.primary_peer_id().to_string();
    let writer = peers.writer_handle_for(&me).expect("a writer for the primary peer");
    for (peer, origin) in &doc.origins {
        // `""` is same-origin: the page's own, which from here is the domain.
        let origin = if origin.is_empty() { base.as_str() } else { origin.as_str() };
        let apps_only = doc.apps_only.contains(peer);
        if let Err(e) = crate::domain::content_site::origins::adopt_deployment_origin(&peers, &me, peer, origin, apps_only, 5_000).await {
            lines.push(format!("   adopt {peer}: {e}"));
        }
    }
    let sources = crate::shell::views::games::scoped_set_origins(&peers, &me, &crate::domain::apps::sources::AppScope::Estate);

    let mut clean = true;
    let mut declared: BTreeMap<String, usize> = BTreeMap::new();
    let mut asked: Vec<&str> = Vec::new();
    for s in &sources {
        let Some(origin) = &s.origin else { continue };
        if asked.contains(&s.apps_peer.as_str()) {
            continue;
        }
        asked.push(&s.apps_peer);
        let art = ForeignArtifact::ApplicationCatalog { peer: s.apps_peer.clone() };
        lines.push(format!("   {} @ {origin}: signed root says {}", s.apps_peer, signed(src, &art, origin).await));
        let got = ensure_current(src, &writer, held_hash_at(&peers.folder_peer(&me), &art), origin, &art, entity_sdk::exchange::Trigger::Need).await;
        lines.push(format!("      §2.4 catalog {}", outcome(&got)));
        if let Some(e) = peers.get_entity(&me, &application::catalog_path(&s.apps_peer)) {
            if let Ok(cat) = ApplicationCatalog::from_entity(&e) {
                declared.insert(s.apps_peer.clone(), cat.entries.len());
            }
            continue;
        }
        if matches!(got, Currency::Unavailable(_) | Currency::NotKept(_)) {
            clean = false;
        }
        // No §2.4 catalog: the per-set ones, as the window asks them.
        for set in paths::APP_SETS {
            let art = ForeignArtifact::AppCatalog { peer: s.apps_peer.clone(), set: set.to_string() };
            let root = signed(src, &art, origin).await;
            let got = ensure_current(src, &writer, held_hash_at(&peers.folder_peer(&me), &art), origin, &art, entity_sdk::exchange::Trigger::Need).await;
            lines.push(format!("      per-set {set}: signed root says {root}; {}", outcome(&got)));
            if let Some(e) = peers.get_entity(&me, &paths::catalog_path(&s.apps_peer, set)) {
                *declared.entry(s.apps_peer.clone()).or_default() += DeployedCatalog::from_entity(&e).entries.len();
            }
        }
    }

    let l = read_launcher(&peers.folder_peer(&me), &sources);
    let mut listed: BTreeMap<&str, usize> = BTreeMap::new();
    let mut keys: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
    for a in &l.apps {
        *listed.entry(a.publisher.as_str()).or_default() += 1;
        *keys.entry((a.publisher.as_str(), a.set, a.id.as_str())).or_default() += 1;
    }
    lines.push(format!("   listed {} apps", l.apps.len()));
    for (publisher, n) in &listed {
        let d = declared.get(*publisher).copied().unwrap_or(0);
        let flag = if *n == d { "" } else { "   ⛔ listed ≠ declared" };
        if *n != d {
            clean = false;
        }
        lines.push(format!("   {publisher}: listed {n}, its catalogs declare {d}{flag}"));
        // A small list is named, so *whose apps are these* has an answer without a browser.
        if *n <= 5 {
            let ids: Vec<String> =
                l.apps.iter().filter(|a| a.publisher == *publisher).map(|a| format!("{}/{}", a.set, a.id)).collect();
            lines.push(format!("      {}", ids.join(" · ")));
        }
    }
    for ((publisher, set, id), n) in keys.iter().filter(|(_, n)| **n > 1) {
        clean = false;
        lines.push(format!("   ⛔ {publisher} lists {set}/{id} {n} times"));
    }
    for note in &l.notes {
        if let LauncherNote::IdClaimedBySeveralPublishers { .. } = note {
            clean = false;
        }
        lines.push(format!("   note: {note}"));
    }
    (lines, clean)
}

#[tokio::test]
#[ignore = "live: needs APP_LISTING_DOMAINS and the network — `make app-listing-check`"]
async fn app_listing_live() {
    let Ok(domains) = std::env::var("APP_LISTING_DOMAINS") else {
        eprintln!(">>> app_listing_live SKIPPED: APP_LISTING_DOMAINS is not set");
        return;
    };
    let scratch = std::env::temp_dir().join(format!("app-listing-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let src = Curl { scratch: scratch.clone() };
    let mut dirty = Vec::new();
    for domain in domains.split_whitespace() {
        let (lines, clean) = one_domain(domain, &src).await;
        for line in lines {
            println!("{line}");
        }
        if !clean {
            dirty.push(domain.to_string());
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(dirty.is_empty(), "not clean: {dirty:?} (see the lines above)");
}
