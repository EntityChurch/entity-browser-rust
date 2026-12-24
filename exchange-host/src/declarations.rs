//! ⭐⭐ **The kept set, derived** — `DESIGN-2026-12-07-g` §4, as corrected by §12.
//!
//! DX §6.6: *intent is a durable declaration with a withdrawal act.* We mint
//! none. Each kind below is a record the person already wrote, read where it is
//! written, and withdrawn by the act that removes it:
//!
//! | kind | declaration | withdrawn by |
//! |---|---|---|
//! | [`KeptSubject::Feed`] | a follow, `feed-follows/{author}` | unfollow |
//! | [`KeptSubject::Folder`] | a folder member, `folder-members/{folder}/{remote}` | stop syncing |
//! | [`KeptSubject::Conversation`] | a conversation keep, `conversation-keeps/{conversation}/{other}` (`B-333`) | stop keeping |
//! | [`KeptSubject::AppCatalog`] | an adoption, **page only** (below) | removing the app |
//!
//! **This is the population** (`AP77`): the peers kept in reach are
//! [`reach_set`] of it, never the open windows or the recent clicks (D3).
//!
//! ⚠ **A named asymmetry (D7), §12 item 2.** Adoptions are read by the app
//! (`domain::apps::adoption`, whose codec needs the app's `EntityRef`), and B
//! hosts no apps, so [`kept_set`] does not read them: the page adds them with
//! [`Kept::app_catalog`] and watches [`adoptions`'s prefix] itself. When B hosts
//! apps, the codec moves here and the asymmetry goes.
//!
//! ⛔ **A share is not a keep** (DX §20-6, arch `-08-m` `A-08g-5`; `B-333`). Until 12-08 (g)
//! a conversation was kept because we shared our side of it, so *stop letting them read
//! me* also stopped *reading them*. The keep is its own record now;
//! [`conversation_shares`] is how the one-shot migration finds the conversations the
//! shares used to keep.
//!
//! [`adoptions`'s prefix]: KeptSubject::AppCatalog

use std::collections::BTreeSet;

use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_convention::chat::CONVERSATION_KEEP_TYPE;
use entity_browser_convention::feed::FEED_FOLLOW_TYPE;
use entity_browser_files_host::port::{self, FolderPeer};
use entity_browser_files_host::share::{Audience, Share, ShareTarget};

/// One thing this peer keeps current, and the peer it is kept from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeptSubject {
    /// A followed author's feed: FEED, owned by the author.
    Feed { author: String },
    /// A folder, pulled from one member: FILES, shared.
    Folder { folder: String, member: String },
    /// The other member's side of a conversation: CHAT, one owned leg per member.
    Conversation { conversation: String, other: String },
    /// An adopted app's publisher catalog (`APPLICATION` §2.4). Page only.
    AppCatalog { publisher: String },
}

/// A kept subject and the declaration that keeps it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kept {
    pub subject: KeptSubject,
    /// The record that declared it, in this peer's tree: what withdrawing removes.
    pub declared_at: String,
}

impl Kept {
    /// An adopted app's catalog, declared by the adoption at `declared_at`: the
    /// page's one addition to [`kept_set`] (the module's asymmetry).
    pub fn app_catalog(publisher: impl Into<String>, declared_at: impl Into<String>) -> Self {
        Kept { subject: KeptSubject::AppCatalog { publisher: publisher.into() }, declared_at: declared_at.into() }
    }

    /// The peer this subject is kept from: whose tree holds what we keep.
    pub fn peer(&self) -> &str {
        match &self.subject {
            KeptSubject::Feed { author } => author,
            KeptSubject::Folder { member, .. } => member,
            KeptSubject::Conversation { other, .. } => other,
            KeptSubject::AppCatalog { publisher } => publisher,
        }
    }
}

/// Every prefix [`kept_set`] reads, for one watch over all of them
/// (`Trigger::DeclarationChanged`).
fn declaration_prefixes(me: &str) -> Vec<String> {
    vec![
        app_paths::feed_follows_prefix(APP_ID, me),
        app_paths::folder_members_prefix(APP_ID, me),
        app_paths::conversation_keeps_prefix(APP_ID, me),
    ]
}

/// ⭐ **The kept set**, sorted: every follow, folder member and conversation keep
/// in `me`'s own tree. A row under one of those prefixes that is not that kind of
/// declaration is skipped, and does not hide the others.
pub fn kept_set(port: &dyn FolderPeer, me: &str) -> Vec<Kept> {
    let mut out = Vec::new();

    let follows = app_paths::feed_follows_prefix(APP_ID, me);
    for entry in port.list(&follows) {
        let Some(author) = entry.path.strip_prefix(&follows) else { continue };
        if author.is_empty() || author.contains('/') || author == me {
            continue;
        }
        if port.read(&entry.path).entity().is_some_and(|e| e.entity_type == FEED_FOLLOW_TYPE) {
            out.push(Kept { subject: KeptSubject::Feed { author: author.to_string() }, declared_at: entry.path.clone() });
        }
    }

    for (folder, member) in entity_browser_files_host::members::list_members(port, me) {
        let declared_at = app_paths::folder_member_path(APP_ID, me, &folder, &member);
        out.push(Kept { subject: KeptSubject::Folder { folder, member }, declared_at });
    }

    let keeps = app_paths::conversation_keeps_prefix(APP_ID, me);
    for entry in port.list(&keeps) {
        let Some((conversation, other)) = entry.path.strip_prefix(&keeps).and_then(|k| k.split_once('/')) else { continue };
        if conversation.is_empty() || conversation.contains('/') || other.is_empty() || other.contains('/') || other == me {
            continue;
        }
        if port.read(&entry.path).entity().is_some_and(|e| e.entity_type == CONVERSATION_KEEP_TYPE) {
            out.push(Kept {
                subject: KeptSubject::Conversation { conversation: conversation.to_string(), other: other.to_string() },
                declared_at: entry.path.clone(),
            });
        }
    }

    out.sort();
    out.dedup();
    out
}

/// The conversation and its other members, when `share` (decoded) is `me`'s share of
/// that conversation's messages: what kept a conversation before `B-333`, and
/// what its one-shot migration seeds keeps from. A public or self-only share
/// names nobody.
pub fn conversation_shares(share: &Share, me: &str) -> Option<(String, Vec<String>)> {
    let ShareTarget::Prefix(target) = &share.target else { return None };
    let conversation = app_paths::conversation_of_messages_prefix(me, target)?;
    let Audience::Direct(members) = &share.audience else { return None };
    let others: Vec<String> = members.iter().filter(|m| m.grantee != me).map(|m| m.grantee.clone()).collect();
    (!others.is_empty()).then(|| (conversation.to_string(), others))
}

/// The peers `kept` names: the population a reach policy keeps dialable
/// (design §6), and nothing else.
pub fn reach_set(kept: &[Kept]) -> BTreeSet<String> {
    kept.iter().map(|k| k.peer().to_string()).collect()
}

/// A watch over every declaration prefix: dirty when what is kept may have
/// changed. **Starts dirty** (the port's contract), so the first look is a
/// start-up pass.
pub struct Declarations {
    watch: Box<dyn port::Watch>,
}

impl Declarations {
    /// `extra`: the prefixes a host reads beyond [`declaration_prefixes`] (the
    /// page's adoptions).
    pub fn new(port: &dyn FolderPeer, extra: &[String]) -> Self {
        let mut prefixes = declaration_prefixes(&port.peer_id());
        prefixes.extend(extra.iter().cloned());
        Declarations { watch: port.watch(&prefixes) }
    }

    /// Whether a declaration changed since the last call.
    pub fn take_changed(&self) -> bool {
        self.watch.take_dirty()
    }
}
