//! ⭐ **What this peer keeps current, on the page** — the standard kinds (`peer-duties`) plus the two
//! kinds only the page can keep yet (`DESIGN-2026-12-08-j` §3; `DESIGN-2026-12-07-g` §12).
//!
//! ⚠ **The asymmetry is here and nowhere else (D7):** an adopted app's publisher catalog is kept
//! through `foreign_cache` and declared by an adoption, and both are still the app crate's, so the
//! page adds [`AppCatalogKind`] as a **named extra** and B does not. `B-341` step 3 moves them to a
//! package and the extra becomes a standard kind. ⭐ The kind is written over the port like every
//! other one, so that move is a file move. The second, the connections' profiles (`B-441`), is page-only too.

use std::rc::Rc;

pub use entity_sdk_exchange::declarations::*;
pub use entity_sdk_exchange::kept_current::{KeptKind, Status};
use entity_sdk_exchange::kept_current::HostPorts;
use crate::adapters::entity::dispatch_ext::DispatchExt;
#[cfg(test)]
pub use entity_sdk_exchange::kept_current::{declaration_prefixes, kept_set, KeptCurrent};
pub use entity_sdk_chat::kept::conversation_shares;
use entity_sdk_port::port::HostPeer;
use entity_sdk::exchange::{LocalBoxFuture, Trigger};

use crate::domain::apps::adoption;

/// The app-catalog kind's name.
pub const APP_CATALOG: &str = "app-catalog";

/// The kept subject for `publisher`'s application catalog.
pub fn app_catalog_subject(publisher: &str) -> KeptSubject {
    KeptSubject::new(APP_CATALOG, publisher, publisher)
}

/// The page's named extras beyond the standard kinds (`peer-duties`); profiles are `B-441`'s.
pub fn page_extra_kinds() -> Vec<Rc<dyn KeptKind<HostPorts>>> {
    vec![Rc::new(AppCatalogKind), Rc::new(crate::adapters::connectivity::self_names::ProfileKind)]
}

/// Every kind the page keeps: the standard ones, then its extras. (The roster composes the same.)
#[cfg(test)]
pub fn page_kinds() -> Vec<Rc<dyn KeptKind<HostPorts>>> {
    let mut kinds = entity_sdk_duties::standard_kinds();
    kinds.extend(page_extra_kinds());
    kinds
}

/// ⭐ **An adopted app's publisher catalog** (`APPLICATION` §2.4), kept through `foreign_cache`, the
/// HTTP cache every Apps surface already reads. Declared by each adoption.
pub struct AppCatalogKind;

impl KeptKind<HostPorts> for AppCatalogKind {
    fn kind(&self) -> &'static str {
        APP_CATALOG
    }

    fn declaration_prefixes(&self, me: &str) -> Vec<String> {
        vec![adoption::adoptions_prefix(me)]
    }

    fn declared(&self, port: &dyn HostPeer) -> Vec<Kept> {
        let me = port.peer_id();
        adoption::list(port)
            .into_iter()
            .map(|a| Kept { subject: app_catalog_subject(&a.publisher), declared_at: adoption::adoption_path(&me, &a.publisher, &a.id) })
            .collect()
    }

    fn pass(&self, port: &dyn HostPeer, kept: &Kept, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, Status>> {
        use crate::domain::content_site::foreign_cache::{self, ForeignArtifact};
        let publisher = kept.subject.id.clone();
        let art = ForeignArtifact::ApplicationCatalog { peer: publisher.clone() };
        // Captured now: nothing borrows the port across the await.
        let held = foreign_cache::held_hash_at(port, &art);
        let origin = entity_sdk_published::origins::origin_of(port, &publisher);
        let writer = port.dispatch().map(|d| crate::adapters::entity::dispatch_handle::DispatchHandle::from_dispatch(&d));
        let src = port.bytes();
        Some(Box::pin(async move {
            let (Some(origin), Some(writer)) = (origin, writer) else {
                // Could not look: no address for this publisher, or no writer here.
                return status(trigger, now, false, false, "no origin is known for this publisher".into()); // i18n-ignore — a status field
            };
            let Some(src) = src else {
                return status(trigger, now, false, false, "this host fetches nothing over HTTP".into()); // i18n-ignore — a status field
            };
            match foreign_cache::ensure_current(&*src, &writer, held, &origin, &art, trigger).await {
                foreign_cache::Currency::Fetched(_) => status(trigger, now, true, true, "updated".into()), // i18n-ignore — a status field
                foreign_cache::Currency::Unchanged => status(trigger, now, true, false, "current".into()), // i18n-ignore — a status field
                foreign_cache::Currency::Unbound => {
                    status(trigger, now, true, true, "the publisher no longer publishes it".into()) // i18n-ignore — a status field
                }
                foreign_cache::Currency::NotKept(e) => status(trigger, now, true, false, format!("fetched, and not kept: {e}")), // i18n-ignore — a status field
                // DX §6.6: nothing came back is *could not look*.
                foreign_cache::Currency::Unavailable(o) => {
                    let looked = !matches!(o, entity_sdk::exchange::AttemptOutcome::Unheard);
                    status(trigger, now, looked, false, foreign_cache::outcome_words(&o))
                }
                // A timer pass over HTTP: not allowed to look, and says so.
                foreign_cache::Currency::NotLooked => status(trigger, now, false, false, "not looked: a timer pass does not fetch".into()), // i18n-ignore — a status field
            }
        }))
    }
}

fn status(trigger: Trigger, at: f64, looked: bool, changed: bool, outcome: String) -> Status {
    Status { trigger, looked, changed, work_left: false, outcome, at }
}

/// `B-333`'s migration. Compiled where it runs: the page's boot (wasm) and the tests.
#[cfg(any(test, target_arch = "wasm32"))]
pub use migration::*;

#[cfg(any(test, target_arch = "wasm32"))]
mod migration {
    use super::*;
    use crate::adapters::entity::peers::{rewrite_awaited, Rewrite};
    use crate::adapters::entity::dispatch_handle::DispatchHandle;
    use crate::domain::share::conversation;

    /// `B-333`'s one-shot marker: this peer's conversation keeps were seeded from the
    /// shares that used to keep them. Local state, never read by a counterpart.
    pub fn conversation_keeps_migrated_path(me: &str) -> String {
        crate::app_paths::settings_path(crate::app_paths::APP_ID, me, "migrations/conversation-keeps-from-shares")
    }

    const MIGRATION_TYPE: &str = "app/state/migration";

    /// What [`seed_conversation_keeps`] did.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Seeded {
        /// It ran before on this peer: nothing read, nothing written.
        Already,
        /// Every conversation share was read, and this many keeps now stand for them.
        Done(usize),
        /// ⛔ A read or a write did not complete: **no marker was written**, so the
        /// next start-up runs it again. The keeps written so far stay (each is a create).
        NotYet(String),
    }

    /// ⭐⭐ **`B-333`'s migration, once per peer: every conversation our share kept
    /// gets its own keep** (DX §20-6). Before it, [`kept_set`] read a conversation
    /// from our share of it; after it, from a keep record. Without this step every
    /// existing conversation would quietly stop being kept.
    ///
    /// Only from the shares that exist now: a conversation whose share the person
    /// took back was not kept before, and is not kept after (behaviour unchanged).
    ///
    /// ⛔ **Read awaited, and the marker last.** A cold store read as *no shares* and
    /// then marked done would drop every conversation for good; so the listing and
    /// each share are read awaited, and the marker is written only after every keep
    /// landed. Each keep is a create, so a second run after a partial one is safe.
    pub async fn seed_conversation_keeps(writer: DispatchHandle, me: String) -> Seeded {
        let marker = conversation_keeps_migrated_path(&me);
        match writer.load_at(&marker).await {
            Ok(Some(_)) => return Seeded::Already,
            Ok(None) => {}
            Err(e) => return Seeded::NotYet(format!("the marker could not be read: {e}")),
        }
        let shares_prefix = crate::app_paths::shares_prefix(crate::app_paths::APP_ID, &me);
        let bound = match writer.bound_paths_under(&shares_prefix).await {
            Ok(b) => b,
            Err(e) => return Seeded::NotYet(format!("the shares could not be listed: {e}")),
        };
        let mut kept = 0;
        for (path, _) in bound {
            let Some(key) = path.strip_prefix(&shares_prefix) else { continue };
            if key.is_empty() || key.contains('/') {
                continue;
            }
            let entity = match writer.load_at(&path).await {
                Ok(Some(e)) => e,
                Ok(None) => continue,
                Err(e) => return Seeded::NotYet(format!("a share could not be read: {e}")),
            };
            let Ok(share) = crate::domain::share::decode_share(&entity, &me) else { continue };
            let Some((room, others)) = conversation_shares(&share, &me) else { continue };
            for other in others {
                if !conversation::keep(writer.clone(), me.clone(), room.clone(), other).await {
                    return Seeded::NotYet("a keep was refused".into());
                }
                kept += 1;
            }
        }
        let Ok(done) = entity_entity::Entity::new(MIGRATION_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))) else {
            return Seeded::NotYet("the marker would not encode".into());
        };
        match rewrite_awaited(writer, marker, move |now| now.is_none().then(|| done.clone())).await {
            Rewrite::NotYet | Rewrite::Refused => Seeded::NotYet("the marker was refused".into()),
            _ => Seeded::Done(kept),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::adapters::entity::peers::Peers;
    use entity_sdk_feed::kept::{kept_subject as feed_subject, KIND as FEED};
    use entity_sdk_chat::kept::{conversation_subject, CONVERSATION};
    use entity_sdk_files::kept::{folder_subject, FOLDER};

    /// The page's kept set over its own port: every kind it keeps.
    fn page_kept_set(peers: &Peers, me: &str) -> Vec<Kept> {
        kept_set(&peers.folder_peer(me), &page_kinds())
    }
    use crate::domain::apps::adoption::Adoption;
    use crate::domain::feed::feed_follows;
    use crate::domain::files::{folder_sync, person_files};
    use crate::domain::share::{self, conversation, Share};
    use entity_sdk_files::members::add_member;
    use entity_peer::transport::MemoryTransportRegistry;

    const NOW: u64 = 1_765_000_000_000;

    fn other() -> String {
        Peers::new_direct().primary_peer_id().to_string()
    }

    /// The watch's change arrives after the write is readable (the store notifies
    /// asynchronously, measured here: a read that already shows the write can run
    /// before the callback). So wait on the watch itself, bounded.
    async fn changed(d: &Declarations) -> bool {
        for _ in 0..50 {
            if d.take_changed() {
                return true;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(10).await;
        }
        false
    }

    async fn settle<T: PartialEq + std::fmt::Debug>(mut probe: impl FnMut() -> T, want: T) -> T {
        for _ in 0..50 {
            let got = probe();
            if got == want {
                return got;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(10).await;
        }
        probe()
    }

    /// ⭐⭐ **`B-323` slice 3a: the kept set is the declarations, and it agrees with
    /// every reader that shows them (AP83).** One peer declares one of each kind
    /// through the app's own writers; the kept set names exactly those, each
    /// kind's count is what its own reader shows, a non-declaration under each
    /// prefix is not kept, and each withdrawal act drops its subject.
    #[tokio::test]
    async fn the_kept_set_is_the_declarations_and_agrees_with_every_reader() {
        let registry = MemoryTransportRegistry::new();
        let (peers, me, _h) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch = peers.dispatch_handle(&me).expect("routed");
        let writer = peers.dispatch_handle(&me).expect("a local writer");
        let (author, member, chat, publisher) = (other(), other(), other(), other());
        let declarations = Declarations::new(&peers.folder_peer(&me) as &dyn entity_sdk_port::port::HostPeer, &declaration_prefixes(&page_kinds(), &me));
        assert!(declarations.take_changed(), "the first look is a start-up pass");

        // A follow, a folder member, a conversation share, an adoption.
        feed_follows::follow(&peers, &me, &author, NOW);
        let folder = person_files::create_folder(&dispatch, "Notes").await.expect("a folder");
        add_member(&dispatch, &folder.id, &member, "Notes").await.expect("a member");
        assert!(conversation::apply_default(writer.clone(), me.clone(), "ROOM".into(), chat.clone(), NOW).await);
        let adopted = Adoption { publisher: publisher.clone(), id: "calc".into(), release: entity_hash::Hash::compute("t", b"r"), taken_at: Some(NOW), extra: vec![] };
        peers.seed_write(&me, adoption::adoption_path(&me, &publisher, "calc"), adopted.to_entity());
        // Not declarations, under the same prefixes: another type at a follow's
        // address, and a share that is not a conversation's.
        let stray = entity_entity::Entity::new("app/feed/not-a-follow", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        peers.seed_write(&me, entity_sdk_convention::app_paths::feed_follow_path(entity_sdk_convention::app_paths::CONVENTION_NS, &me, &other()), stray);
        let folder_share = Share::folder(&me, &folder.id, "Notes", vec![share::AudienceMember::direct(other(), NOW)], NOW);
        share::publish_share(&writer, &me, &folder_share).expect("a share");

        let want = vec![
            feed_subject(&author),
            folder_subject(&folder.id, &member),
            conversation_subject("ROOM", &chat),
            app_catalog_subject(&publisher),
        ];
        let mut want_sorted = want.clone();
        want_sorted.sort();
        let subjects = || page_kept_set(&peers, &me).into_iter().map(|k| k.subject).collect::<Vec<_>>();
        assert_eq!(settle(subjects, want_sorted.clone()).await, want_sorted, "the kept set is the four declarations, no more");

        // AP83: each kind's count is its own reader's.
        let kept = page_kept_set(&peers, &me);
        let count = |f: fn(&KeptSubject) -> bool| kept.iter().filter(|k| f(&k.subject)).count();
        assert_eq!(count(|s| s.kind == FEED), feed_follows::list(&peers, &me).len(), "follows");
        assert_eq!(count(|s| s.kind == FOLDER), folder_sync::members(&peers, &me).len(), "folder members");
        assert_eq!(count(|s| s.kind == APP_CATALOG), adoption::list(&peers.folder_peer(&me)).len(), "adoptions");
        assert!(!conversation::taken_back(&peers.folder_peer(&me), "ROOM", &chat), "the conversation share stands");
        assert_eq!(reach_set(&kept), [&author, &member, &chat, &publisher].into_iter().cloned().collect(), "the reach set is the kept set's peers");
        assert!(changed(&declarations).await, "writing declarations dirtied the watch");

        // ⛔ `B-333`, DX §20-6: a share is not a keep. Taking the share back
        // (*they may no longer read me*) leaves the conversation kept.
        share::withdraw_share(&writer, &me, &Share::conversation(&me, "ROOM", &chat, 0).id());
        assert!(settle(|| conversation::taken_back(&peers.folder_peer(&me), "ROOM", &chat), true).await, "the share is gone");
        assert!(
            page_kept_set(&peers, &me).iter().any(|k| k.subject == conversation_subject("ROOM", &chat)),
            "taking the share back must not stop keeping the conversation"
        );

        // Each withdrawal act drops its subject.
        feed_follows::unfollow(&peers, &me, &author);
        assert!(entity_sdk_chat::keep::stop_keeping(writer.clone(), me.clone(), "ROOM".into(), chat.clone()).await);
        peers.seed_remove(&me, adoption::adoption_path(&me, &publisher, "calc"));
        let left = vec![folder_subject(&folder.id, &member)];
        assert_eq!(settle(subjects, left.clone()).await, left, "unfollow, stop keeping and remove each withdrew one");
        assert!(changed(&declarations).await, "a withdrawal dirtied the watch");
    }

    /// ⭐⭐ **`B-333`'s migration: every conversation our share kept gets its own
    /// keep, once, and a person's later withdrawal stands.** The pre-`B-333`
    /// state is written by hand: a conversation share and no keep (A), a
    /// conversation whose share was taken back (B), and a folder share. Only A is
    /// seeded; a second run reads the marker and does nothing; and a keep the
    /// person withdraws after the migration is not brought back by a third.
    /// Falsifiers: seeding from every marker (B kept), no marker (C comes back).
    #[tokio::test]
    async fn the_conversations_our_shares_kept_are_kept_after_the_migration_once() {
        let (peers, me, _h) = spawn_peer_on_registry(MemoryTransportRegistry::new());
        tokio::task::yield_now().await;
        let dispatch = peers.dispatch_handle(&me).expect("routed");
        let writer = peers.dispatch_handle(&me).expect("a local writer");
        let (a, b) = (other(), other());
        // A: shared, as every conversation opened before `B-333` is.
        assert!(conversation::publish(writer.clone(), me.clone(), "ROOM-A".into(), a.clone(), NOW).await);
        // B: opened and taken back (a share written and withdrawn).
        assert!(conversation::publish(writer.clone(), me.clone(), "ROOM-B".into(), b.clone(), NOW).await);
        share::withdraw_share(&writer, &me, &Share::conversation(&me, "ROOM-B", &b, 0).id());
        // Not a conversation.
        let folder = person_files::create_folder(&dispatch, "Notes").await.expect("a folder");
        let folder_share = Share::folder(&me, &folder.id, "Notes", vec![share::AudienceMember::direct(other(), NOW)], NOW);
        share::publish_share(&writer, &me, &folder_share).expect("a share");
        let conversations = || {
            page_kept_set(&peers, &me).into_iter().filter(|k| k.subject.kind == CONVERSATION).map(|k| k.subject).collect::<Vec<_>>()
        };
        assert!(conversations().is_empty(), "before the migration no keep exists, so nothing is kept");

        assert_eq!(seed_conversation_keeps(writer.clone(), me.clone()).await, Seeded::Done(1), "only the conversation still shared");
        let want = vec![conversation_subject("ROOM-A", &a)];
        assert_eq!(settle(conversations, want.clone()).await, want);
        assert_eq!(seed_conversation_keeps(writer.clone(), me.clone()).await, Seeded::Already, "once per peer");

        // The person stops keeping A after the migration; a later start-up must not undo it.
        assert!(entity_sdk_chat::keep::stop_keeping(writer.clone(), me.clone(), "ROOM-A".into(), a.clone()).await);
        assert!(
            peers.has_entity(&me, &crate::app_paths::share_path(crate::app_paths::APP_ID, &me, &Share::conversation(&me, "ROOM-A", &a, 0).id())),
            "stopping keeping leaves the share: they may still read us"
        );
        assert_eq!(seed_conversation_keeps(writer.clone(), me.clone()).await, Seeded::Already);
        assert_eq!(settle(conversations, vec![]).await, vec![], "a withdrawal made after the migration stands");
    }

    /// ⭐⭐ **`B-323` 3b: a kept catalog is reconciled at start-up with no window
    /// open, and a timer pass claims nothing** (design §7 step 3's gate). One
    /// adoption, one publisher at an HTTP origin, the duty alone: the start-up
    /// pass fetches and holds the catalog and says it looked; the next pass waits
    /// for the self-spaced timer; the timer pass may not fetch over HTTP (DX §20-4)
    /// and says it did not look; withdrawing the adoption drops the subject from
    /// the status. Falsifiers: a timer pass run as a start-up one (it looks), and a
    /// duty that runs again before its timer (the second `plan`).
    #[tokio::test]
    async fn a_kept_catalog_is_reconciled_at_start_up_and_a_timer_pass_claims_nothing() {
        use crate::domain::apps::catalog::APP_APPLICATION_CATALOG_TYPE;
        use crate::domain::apps::foreign::CATALOG_KEY;
        use crate::domain::content_site::foreign_cache::{held_hash_at, ForeignArtifact};
        use crate::domain::content_site::http_poll::fixture::{FixtureBinSource, PublishedFixture};

        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let publisher = other();
        let origin = "http://publisher.example";
        crate::domain::content_site::origins::set_origin(&peers, &me, &publisher, origin);
        let mut fx = PublishedFixture::new(origin);
        let catalog = entity_entity::Entity::new(APP_APPLICATION_CATALOG_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        fx.publish(&format!("{publisher}/{CATALOG_KEY}.bin"), &catalog);
        let adopted = Adoption { publisher: publisher.clone(), id: "calc".into(), release: entity_hash::Hash::compute("t", b"r"), taken_at: Some(NOW), extra: vec![] };
        peers.seed_write(&me, adoption::adoption_path(&me, &publisher, "calc"), adopted.to_entity());

        let inner = peers.folder_peer(&me);
        let port = entity_sdk_port::port::WithBytes { inner: &inner, bytes: Some(std::rc::Rc::new(FixtureBinSource(fx))) };
        let mut duty = KeptCurrent::new(&port, page_extra_kinds());
        let art = ForeignArtifact::ApplicationCatalog { peer: publisher.clone() };
        let subject = app_catalog_subject(&publisher);
        assert!(held_hash_at(&peers.folder_peer(&me), &art).hex().is_none(), "nothing is held before the start-up pass");

        // Start-up: the duty alone, no window.
        duty.plan(&port, 0.0).expect("the start-up pass is due").await;
        assert_eq!(held_hash_at(&peers.folder_peer(&me), &art).hex(), Some(catalog.content_hash.to_hex()), "the catalog is held");
        let s = duty.status()[&subject].clone();
        assert!(s.trigger == Trigger::Startup && s.looked && s.changed, "{s:?}");

        // One pass, then the timer, spaced from the end of that pass.
        assert!(duty.plan(&port, 1.0).is_none(), "nothing is due before the timer");
        let at = duty.next_timer_at().expect("the timer is set when a pass ends");
        assert!(at > 1.0);

        // The timer pass: not allowed to fetch over HTTP, and it says so.
        duty.plan(&port, at).expect("the timer is due").await;
        let s = duty.status()[&subject].clone();
        assert!(s.trigger == Trigger::Timer && !s.looked && !s.changed, "a timer pass claims nothing: {s:?}");

        // Withdrawing the adoption: the subject is no longer kept, or shown.
        peers.seed_remove(&me, adoption::adoption_path(&me, &publisher, "calc"));
        let mut pass = None;
        for _ in 0..50 {
            pass = duty.plan(&port, at + 1.0);
            if pass.is_some() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(10).await;
        }
        pass.expect("a withdrawn declaration is a change").await;
        assert!(duty.status().is_empty(), "what is shown is what is kept: {:?}", duty.status());
    }
}

