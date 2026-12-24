//! The FEED reader moved to `feed-host::read` (B-324 slice 4c); re-exported at its old path.

pub use entity_sdk_feed::read::*;

// What the tests read beside the re-export: the body's own imports went with it to the package.
#[cfg(test)]
use std::future::Future;
#[cfg(test)]
use std::pin::Pin;
#[cfg(test)]
use entity_entity::Entity;
#[cfg(test)]
use crate::domain::feed::{entry_key, index_head_key, index_page_key, signature_key, FeedEntry, IndexHead, IndexPage};

#[cfg(test)]
mod tests {
    use super::*;

    /// **The trait is usable by an implementation that cannot answer
    /// immediately** — which is every real one.
    ///
    /// A source whose future is not ready on first poll must still work. This is
    /// the property a synchronous `TreeSource` could not have, and it is the
    /// whole reason this module exists apart from `feed_publish`: the trait's
    /// old shape was decided by a test double that always had the answer in
    /// hand, and no real source ever does.
    #[test]
    fn a_source_that_answers_later_is_still_a_source() {
        struct Deferred(Tree, std::cell::Cell<u32>);
        impl TreeSource for Deferred {
            fn get(
                &self,
                relative_key: String,
            ) -> Pin<Box<dyn Future<Output = Result<Option<Entity>, SourceError>>>> {
                let found = self.0 .0.get(&relative_key).cloned();
                    let mut polls = 0u32;
                // Pending twice, then ready — a stand-in for a network round
                // trip. A synchronous trait cannot express this at all.
                Box::pin(std::future::poll_fn(move |cx| {
                    polls += 1;
                    if polls < 3 {
                        cx.waker().wake_by_ref();
                        return std::task::Poll::Pending;
                    }
                    std::task::Poll::Ready(Ok(found.clone()))
                }))
            }
        }

        let (tree, author, _) = crate::domain::feed::feed_publish::tests::published_tree(3);
        let deferred = Deferred(tree, std::cell::Cell::new(0));
        let read = block_on(read_feed(&deferred, &author, 10)).expect("a slow source is a source");
        assert_eq!(read.len(), 3);
        assert!(read.iter().all(|r| r.attribution == Attribution::Signed));
    }

    /// A feed that is simply not there is `NoFeedPublished`, and it is a
    /// different answer from an author who has published an empty one.
    ///
    /// ⭐ **This was `NoIndex` until B-17.** The two had been one variant, so a
    /// publisher who does not feed was indistinguishable from an origin we could
    /// not read — and the surface showed the second's words for the first. The
    /// assertion is on the variant and not on the message because the variant is
    /// what `feed_fetch::classify` branches on.
    #[test]
    fn an_author_with_no_feed_at_all_is_its_own_answer() {
        let nothing = Tree::default();
        assert!(matches!(
            block_on(read_feed(&nothing, "QmAuthor", 10)),
            Err(FeedReadError::NoFeedPublished { .. })
        ));
    }

    /// The falsifier for the one above: a head we **could not read** must stay
    /// `NoIndex`. Without this, the B-17 fix is free to swallow every real
    /// failure into *"they do not publish a feed"*.
    #[test]
    fn a_head_we_could_not_read_is_still_no_index() {
        /// A source that fails the head fetch outright — *we could not look*.
        struct Unreadable;
        impl TreeSource for Unreadable {
            fn get(
                &self,
                _relative_key: String,
            ) -> Pin<Box<dyn Future<Output = Result<Option<Entity>, SourceError>>>> {
                Box::pin(std::future::ready(Err("origin served 504".into())))
            }
        }
        assert!(
            matches!(
                block_on(read_feed(&Unreadable, "QmAuthor", 10)),
                Err(FeedReadError::NoIndex { .. })
            ),
            "an unreadable origin was reclassified as a publisher with no feed"
        );
    }

    // -- byte preservation, at the boundary bytes arrive at -----------------

    /// ⭐ **What a reader obtains is kept as served, so that it can be
    /// republished.**
    ///
    /// The whole of the closure precondition, checked where it is cheap: the
    /// bytes on [`Obtained::entity`] are the publisher's, not a re-encode of
    /// [`ReadEntry::entry`], and the author's signature came with them. A
    /// gatherer built on a reader that dropped either one publishes a feed
    /// nobody can be named for.
    #[test]
    fn what_a_reader_obtains_is_kept_as_served_and_its_signature_comes_with_it() {
        let (tree, author, report) = crate::domain::feed::feed_publish::tests::published_tree(3);
        let read = block_on(read_feed(&tree, &author, 10)).expect("the feed reads");
        assert_eq!(read.len(), 3);

        for row in &read {
            let served = tree.0.get(&entry_key(&row.hash)).expect("the tree served it");
            assert_eq!(
                row.obtained.entity.data, served.data,
                "the obtained bytes are not the served bytes"
            );
            assert_eq!(row.obtained.entity.content_hash, row.hash);
            assert!(
                row.obtained.signature.is_some(),
                "FEED-R2's signature was fetched to attribute with and then dropped — \
                 a republisher has nothing to carry"
            );
        }

        // And the round trip a naive gatherer would perform instead — this is
        // the control arm, asserted here so the defect has a name in our tree
        // and not only in the other seat's measurement.
        let re_encoded = read[0].entry.to_entity().unwrap();
        assert_eq!(
            re_encoded.content_hash, read[0].hash,
            "for a body we fully declare the re-encode happens to agree — which is \
             exactly why this is not a property to rely on"
        );
        assert!(report.entry_hashes.contains(&read[0].hash));
    }

    /// ⛔ **A source may omit an entry; it may never substitute one.**
    ///
    /// §6.1 rule 2 draws the line and the two legs this convention adds are
    /// where it bites: the published leg is root-anchored and `SignedSession`
    /// refuses first, but a live peer and a republishing peer each hand over an
    /// entity with nothing above them checking that it is the one the pin
    /// named. Rendering it would attach a signature fetched by the *named*
    /// hash to bytes that are not it.
    #[test]
    fn a_source_answering_a_pin_with_other_bytes_is_refused_rather_than_rendered() {
        let (mut tree, author, report) = crate::domain::feed::feed_publish::tests::published_tree(2);
        let named = report.entry_hashes[0];
        let other = tree
            .0
            .get(&entry_key(&report.entry_hashes[1]))
            .expect("the second entry is published")
            .clone();
        // The substitution: the second entry's bytes, served at the first's key.
        tree.0.insert(entry_key(&named), other);

        match block_on(read_feed(&tree, &author, 10)) {
            Err(FeedReadError::Substituted { named: n, served }) => {
                assert_eq!(n, named);
                assert_ne!(served, named);
            }
            other => panic!("a substituted entry was accepted: {other:?}"),
        }
    }

    /// ⭐ **`Entity.content_hash` is a claim, not a check — the address is
    /// computed.**
    ///
    /// The field is `pub`, and on every source that is not root-anchored it is
    /// simply what the far end put there. A reader that trusted it would fetch
    /// the signature at the *claimed* address, verify it against the *claimed*
    /// address, and attribute bytes that are somebody else's entirely.
    #[test]
    fn a_hash_a_source_filled_in_by_hand_does_not_decide_the_address() {
        let (mut tree, author, report) = crate::domain::feed::feed_publish::tests::published_tree(2);
        let named = report.entry_hashes[0];
        let mut forged = tree.0.get(&entry_key(&report.entry_hashes[1])).unwrap().clone();
        // Bytes of entry 2, wearing entry 1's address.
        forged.content_hash = named;
        tree.0.insert(entry_key(&named), forged);

        assert!(
            matches!(
                block_on(read_feed(&tree, &author, 10)),
                Err(FeedReadError::Substituted { .. })
            ),
            "the struct's own claim about its address was taken as the address"
        );
    }

    // -- the cursor ---------------------------------------------------------

    /// **A source with no index cannot be positioned against, and says so.**
    ///
    /// §4.3 rule 6's enumeration fallback is the live-peer path — the index is a
    /// publish artifact, so an author's own tree holds entries and no pages at
    /// all. There is no `{page, applied}` to record there, and a cursor held
    /// against that author's *published* leg does not transfer: the order on
    /// this leg is reconstructed by us, not authored by them.
    ///
    /// So the position is neither applied nor silently dropped. It is reported
    /// as inapplicable and the caller keeps what it had — which matters because
    /// `feed_route` walks both legs for one author, and a leg that quietly
    /// reset the position would make the other leg re-deliver its whole window
    /// on the next poll.
    #[test]
    fn a_source_with_no_index_reports_that_a_position_does_not_apply_to_it() {
        struct Enumerating(Tree);
        impl TreeSource for Enumerating {
            fn get(
                &self,
                relative_key: String,
            ) -> Pin<Box<dyn Future<Output = Result<Option<Entity>, SourceError>>>> {
                self.0.get(relative_key)
            }
            fn list(
                &self,
                relative_prefix: String,
            ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<String>>, SourceError>>>> {
                let names: Vec<String> = self
                    .0
                     .0
                    .keys()
                    .filter_map(|k| k.strip_prefix(&relative_prefix).map(str::to_string))
                    .collect();
                Box::pin(std::future::ready(Ok(Some(names))))
            }
        }

        let (mut tree, author, report) = crate::domain::feed::feed_publish::tests::published_tree(3);
        tree.0.remove(index_head_key());
        let src = Enumerating(tree);

        // A position that was perfectly valid against this author's published
        // leg — which is the case the outcome is about.
        let held = Cursor { page: 0, applied: report.entry_hashes[0] };
        let w = block_on(read_feed_from(&src, &author, 10, Some(&held))).unwrap();
        assert_eq!(w.resumed, Resumed::Unpositioned);
        assert_eq!(w.entries.len(), 3, "the fallback still read the feed");
        assert_eq!(
            w.next, None,
            "and offered no position, because this source has no pages to name one with"
        );
    }

    /// **Seven ways a walk relates to the position it was given, and each has
    /// its own word.** The count is asserted so an eighth cannot quietly reuse
    /// one — the same reason `Unattributed`'s roster is pinned, and the same
    /// reason `Hydration` ships five labels rather than four.
    ///
    /// Two pairs are the ones a tidy implementation merges, and both would cost
    /// a real answer: [`Resumed::FromPage`] says *expect duplicates* while
    /// [`Resumed::Behind`] says *there is a gap above you* — opposite
    /// instructions; and [`Resumed::ArchiveMovedOn`] is a publisher exercising
    /// §4.3 rule 3 while [`Resumed::PositionAhead`] is one that cannot have.
    #[test]
    fn every_way_a_walk_relates_to_its_position_has_its_own_word() {
        let all = [
            Resumed::FromNewest,
            Resumed::AtCursor,
            Resumed::FromPage { page: 1 },
            Resumed::Behind { held: 1 },
            Resumed::ArchiveMovedOn { held: 0, oldest: 1 },
            Resumed::PositionAhead { held: 9, current: 1 },
            Resumed::Unpositioned,
        ];
        let words: std::collections::BTreeSet<String> =
            all.iter().map(|r| format!("{r:?}")).collect();
        assert_eq!(words.len(), all.len(), "two outcomes render alike: {words:?}");

        // Exhaustive, so an eighth variant is a compile error here rather than a
        // silent seventh-and-a-half.
        let _exhaustive = |r: Resumed| match r {
            Resumed::FromNewest
            | Resumed::AtCursor
            | Resumed::FromPage { .. }
            | Resumed::Behind { .. }
            | Resumed::ArchiveMovedOn { .. }
            | Resumed::PositionAhead { .. }
            | Resumed::Unpositioned => (),
        };
    }
}
