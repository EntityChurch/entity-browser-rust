//! ⭐ **The first producer: a chat message to me** (toolset model §6a's first row, §6b item 5).
//!
//! For each kept conversation, the other member's messages are listed where the kind's pass holds them (at the
//! author's path, in this peer's store — the same read the Chat window makes); a key not in the mark is a new
//! message. **The first look at a conversation is quiet** (history never notifies). One record per conversation,
//! keyed by its id, so a busy conversation is one line that counts up. Raised already seen while a Chat window is
//! talking to that person. Never retracted: a message stays sent.

use std::collections::{BTreeSet, HashMap, HashSet};

use entity_sdk_convention::app_paths::{conversation_keeps_prefix, conversation_messages_prefix, CONVENTION_NS};

use super::{set_mark, Opens, Producer, Raise, Scan};
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::base::notice_record::{self as rec, KIND_CHAT};

#[derive(Default)]
pub struct ChatMessages {
    /// Message prefixes already subscribed (the watch has no per-prefix unsubscribe; the set only grows by kept
    /// members).
    watched: HashSet<String>,
    /// What has been accounted for, as written this session — ahead of the tree while a write is in flight, so a
    /// look a second later never counts the same message twice. The tree's mark is the cold-start truth.
    marks: HashMap<String, BTreeSet<String>>,
}

impl Producer for ChatMessages {
    fn name(&self) -> &'static str {
        KIND_CHAT
    }

    fn start(&mut self, peers: &Peers, system: &str, watch: &mut WindowWatch) {
        peers.watch_prefix(watch, system, conversation_keeps_prefix(CONVENTION_NS, system));
    }

    fn scan(&mut self, cx: &mut Scan<'_>) {
        let (peers, system) = (cx.peers, cx.system);
        let keeps = conversation_keeps_prefix(CONVENTION_NS, system);
        for entry in peers.tree_listing(system, &keeps) {
            let Some((conversation, other)) = entry.path.strip_prefix(&keeps).and_then(|r| r.split_once('/')) else {
                continue;
            };
            if !rec::segment_ok(conversation) || !rec::segment_ok(other) || other == system {
                continue;
            }
            let prefix = conversation_messages_prefix(other, conversation);
            if self.watched.insert(prefix.clone()) {
                peers.watch_prefix(cx.watch, system, prefix.clone());
            }
            let now: BTreeSet<String> = peers
                .tree_listing(system, &prefix)
                .into_iter()
                .filter_map(|e| e.path.strip_prefix(&prefix).filter(|k| rec::segment_ok(k)).map(str::to_string))
                .collect();
            let mark_key = format!("{conversation}.{other}");
            let Some(mark_path) = rec::mark_path(system, KIND_CHAT, &mark_key) else { continue };
            let mark = self
                .marks
                .get(&mark_key)
                .cloned()
                .or_else(|| peers.get_entity(system, &mark_path).as_ref().and_then(rec::mark_from_entity));
            if mark.as_ref() == Some(&now) {
                continue;
            }
            let fresh = rec::new_since(mark.as_ref(), &now);
            // The mark is what is held now (a message the pass removed leaves it too).
            self.marks.insert(mark_key.clone(), now.clone());
            set_mark(peers, system, KIND_CHAT, mark_key, now);
            if fresh.is_empty() {
                continue;
            }
            // The newest of the new ones is the sentence; the path is the author (Chat's `load_messages` rule).
            let newest = fresh
                .iter()
                .filter_map(|k| peers.get_entity(system, &format!("{prefix}{k}")))
                .filter_map(|e| entity_sdk_chat::records::ChatMessage::from_entity(&e))
                .filter(|m| m.conversation_id == conversation)
                .max_by_key(|m| m.sent_at);
            let Some(newest) = newest else { continue };
            let who = crate::shell::views::display_name(peers, other);
            cx.raise(Raise {
                kind: KIND_CHAT.into(),
                key: conversation.to_string(),
                title: crate::i18n::t("notice.chat.title", &[("who", &who)]),
                body: newest.body,
                opens: Opens::Chat { peer: other.to_string() },
                count: fresh.len() as u64,
                seen: cx.on_screen.showing_peer(crate::shell::views::chat::TYPE_NAME, other),
            });
        }
    }
}
