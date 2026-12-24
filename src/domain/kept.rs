//! ⭐ **What this peer keeps current, on the page** — `exchange-host`'s kept set
//! plus the one kind only the page reads (`DESIGN-2026-12-07-g` §12, `B-323`).
//!
//! ⚠ **The asymmetry is here and nowhere else (D7):** adoptions need the app's
//! `EntityRef` codec and B hosts no apps, so the page adds them and B does not.

pub use entity_browser_exchange_host::declarations::*;
pub use entity_browser_exchange_host::kept_current::{KeptCurrent, Keeper, Status};
use entity_sdk::exchange::{LocalBoxFuture, Trigger};

use crate::adapters::entity::peers::Peers;
use crate::domain::apps::adoption;

/// The page's kept set: the package's, plus every adopted app's publisher
/// catalog, sorted.
pub fn page_kept_set(peers: &Peers, me: &str) -> Vec<Kept> {
    let mut out = kept_set(&peers.folder_peer(me), me);
    for a in adoption::list(peers, me) {
        let declared_at = adoption::adoption_path(me, &a.publisher, &a.id);
        out.push(Kept::app_catalog(a.publisher, declared_at));
    }
    out.sort();
    out.dedup();
    out
}

/// The prefixes the page watches beyond the package's: the adoptions.
pub fn page_extra_prefixes(me: &str) -> Vec<String> {
    vec![adoption::adoptions_prefix(me)]
}

/// ⭐ **The page's way of keeping each kind** (`B-323` 3b): an adopted app's
/// publisher catalog through `foreign_cache`, the HTTP cache every Apps surface
/// already reads. The other kinds have their own duty on the page today
/// (`KeptSync` for folders, the feed's poller), so this keeper starts none of them.
pub struct PageKeeper<'a> {
    pub peers: &'a Peers,
    pub me: &'a str,
    pub src: std::rc::Rc<dyn crate::domain::content_site::http_poll::BinSource>,
}

impl Keeper for PageKeeper<'_> {
    fn start(&self, kept: &Kept, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, Status>> {
        use crate::domain::content_site::foreign_cache::{self, ForeignArtifact};
        let KeptSubject::AppCatalog { publisher } = &kept.subject else { return None };
        let art = ForeignArtifact::ApplicationCatalog { peer: publisher.clone() };
        // Captured now: nothing borrows `Peers` across the await.
        let held = foreign_cache::held_hash(self.peers, self.me, &art);
        let origin = crate::domain::content_site::origins::get_origin(self.peers, self.me, publisher);
        let writer = self.peers.writer_handle_for(self.me);
        let src = self.src.clone();
        Some(Box::pin(async move {
            let (Some(origin), Some(writer)) = (origin, writer) else {
                // Could not look: no address for this publisher, or no writer here.
                return status(trigger, now, false, false, "no origin is known for this publisher".into()); // i18n-ignore — a status field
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
    use crate::adapters::entity::writer_handle::WriterHandle;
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
    pub async fn seed_conversation_keeps(writer: WriterHandle, me: String) -> Seeded {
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
    use crate::domain::apps::adoption::Adoption;
    use crate::domain::feed::feed_follows;
    use crate::domain::files::{folder_sync, person_files};
    use crate::domain::share::{self, conversation, Share};
    use entity_browser_files_host::members::add_member;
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
        let writer = peers.writer_handle_for(&me).expect("a local writer");
        let (author, member, chat, publisher) = (other(), other(), other(), other());
        let declarations = Declarations::new(&peers.folder_peer(&me), &page_extra_prefixes(&me));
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
        peers.seed_write(&me, entity_browser_convention::app_paths::feed_follow_path(entity_browser_convention::app_paths::APP_ID, &me, &other()), stray);
        let folder_share = Share::folder(&me, &folder.id, "Notes", vec![share::AudienceMember::direct(other(), NOW)], NOW);
        share::publish_share(&writer, &me, &folder_share).expect("a share");

        let want = vec![
            KeptSubject::Feed { author: author.clone() },
            KeptSubject::Folder { folder: folder.id.clone(), member: member.clone() },
            KeptSubject::Conversation { conversation: "ROOM".into(), other: chat.clone() },
            KeptSubject::AppCatalog { publisher: publisher.clone() },
        ];
        let mut want_sorted = want.clone();
        want_sorted.sort();
        let subjects = || page_kept_set(&peers, &me).into_iter().map(|k| k.subject).collect::<Vec<_>>();
        assert_eq!(settle(subjects, want_sorted.clone()).await, want_sorted, "the kept set is the four declarations, no more");

        // AP83: each kind's count is its own reader's.
        let kept = page_kept_set(&peers, &me);
        let count = |f: fn(&KeptSubject) -> bool| kept.iter().filter(|k| f(&k.subject)).count();
        assert_eq!(count(|s| matches!(s, KeptSubject::Feed { .. })), feed_follows::list(&peers, &me).len(), "follows");
        assert_eq!(count(|s| matches!(s, KeptSubject::Folder { .. })), folder_sync::members(&peers, &me).len(), "folder members");
        assert_eq!(count(|s| matches!(s, KeptSubject::AppCatalog { .. })), adoption::list(&peers, &me).len(), "adoptions");
        assert!(!conversation::taken_back(&peers, &me, "ROOM", &chat), "the conversation share stands");
        assert_eq!(reach_set(&kept), [&author, &member, &chat, &publisher].into_iter().cloned().collect(), "the reach set is the kept set's peers");
        assert!(changed(&declarations).await, "writing declarations dirtied the watch");

        // ⛔ `B-333`, DX §20-6: a share is not a keep. Taking the share back
        // (*they may no longer read me*) leaves the conversation kept.
        share::withdraw_share(&writer, &me, &Share::conversation(&me, "ROOM", &chat, 0).id());
        assert!(settle(|| conversation::taken_back(&peers, &me, "ROOM", &chat), true).await, "the share is gone");
        assert!(
            page_kept_set(&peers, &me).iter().any(|k| k.subject == KeptSubject::Conversation { conversation: "ROOM".into(), other: chat.clone() }),
            "taking the share back must not stop keeping the conversation"
        );

        // Each withdrawal act drops its subject.
        feed_follows::unfollow(&peers, &me, &author);
        assert!(conversation::stop_keeping(writer.clone(), me.clone(), "ROOM".into(), chat.clone()).await);
        peers.seed_remove(&me, adoption::adoption_path(&me, &publisher, "calc"));
        let left = vec![KeptSubject::Folder { folder: folder.id.clone(), member: member.clone() }];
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
        let writer = peers.writer_handle_for(&me).expect("a local writer");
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
            page_kept_set(&peers, &me).into_iter().filter(|k| matches!(k.subject, KeptSubject::Conversation { .. })).map(|k| k.subject).collect::<Vec<_>>()
        };
        assert!(conversations().is_empty(), "before the migration no keep exists, so nothing is kept");

        assert_eq!(seed_conversation_keeps(writer.clone(), me.clone()).await, Seeded::Done(1), "only the conversation still shared");
        let want = vec![KeptSubject::Conversation { conversation: "ROOM-A".into(), other: a.clone() }];
        assert_eq!(settle(conversations, want.clone()).await, want);
        assert_eq!(seed_conversation_keeps(writer.clone(), me.clone()).await, Seeded::Already, "once per peer");

        // The person stops keeping A after the migration; a later start-up must not undo it.
        assert!(conversation::stop_keeping(writer.clone(), me.clone(), "ROOM-A".into(), a.clone()).await);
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
        use crate::domain::content_site::foreign_cache::{held_hash, ForeignArtifact};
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

        let mut duty = KeptCurrent::new(Declarations::new(&peers.folder_peer(&me), &page_extra_prefixes(&me)));
        let keeper = PageKeeper { peers: &peers, me: &me, src: std::rc::Rc::new(FixtureBinSource(fx)) };
        let art = ForeignArtifact::ApplicationCatalog { peer: publisher.clone() };
        let subject = KeptSubject::AppCatalog { publisher: publisher.clone() };
        assert!(held_hash(&peers, &me, &art).hex().is_none(), "nothing is held before the start-up pass");

        // Start-up: the duty alone, no window.
        duty.plan(|| page_kept_set(&peers, &me), &keeper, 0.0).expect("the start-up pass is due").await;
        assert_eq!(held_hash(&peers, &me, &art).hex(), Some(catalog.content_hash.to_hex()), "the catalog is held");
        let s = duty.status()[&subject].clone();
        assert!(s.trigger == Trigger::Startup && s.looked && s.changed, "{s:?}");

        // One pass, then the timer, spaced from the end of that pass.
        assert!(duty.plan(|| page_kept_set(&peers, &me), &keeper, 1.0).is_none(), "nothing is due before the timer");
        let at = duty.next_timer_at().expect("the timer is set when a pass ends");
        assert!(at > 1.0);

        // The timer pass: not allowed to fetch over HTTP, and it says so.
        duty.plan(|| page_kept_set(&peers, &me), &keeper, at).expect("the timer is due").await;
        let s = duty.status()[&subject].clone();
        assert!(s.trigger == Trigger::Timer && !s.looked && !s.changed, "a timer pass claims nothing: {s:?}");

        // Withdrawing the adoption: the subject is no longer kept, or shown.
        peers.seed_remove(&me, adoption::adoption_path(&me, &publisher, "calc"));
        let mut pass = None;
        for _ in 0..50 {
            pass = duty.plan(|| page_kept_set(&peers, &me), &keeper, at + 1.0);
            if pass.is_some() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(10).await;
        }
        pass.expect("a withdrawn declaration is a change").await;
        assert!(duty.status().is_empty(), "what is shown is what is kept: {:?}", duty.status());
    }
}

