//! ⭐ **A kept folder and a kept conversation are kept subjects** — their [`KeptKind`]s, the same on
//! every host (`DESIGN-2026-12-08-j` §3).
//!
//! **Neither has a pass under `KeptCurrent` yet, stated so it is not read as done:**
//! - a folder is kept by its own duty, [`KeptSync`](crate::folder_sync::KeptSync), whose FILES rules
//!   (the pull, the byte pass, the doorbell) stay inside it (`DESIGN-2026-12-07-g` §5.1);
//! - a conversation waits for its keeper (`B-341` step 2: the Chat window's poller becomes this
//!   kind's pass, so a person's messages arrive with no window open).
//!
//! Both are still declared here, so both are in the kept set, and so in reach (`reach_set`).

use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_convention::chat::CONVERSATION_KEEP_TYPE;
use entity_browser_exchange_host::declarations::{Kept, KeptSubject};
use entity_browser_exchange_host::kept_current::{KeptKind, Status};
use entity_browser_host_port::port::HostPeer;
use entity_sdk::exchange::{LocalBoxFuture, Trigger};

use crate::share::{Audience, Share, ShareTarget};

/// The folder kind's name.
pub const FOLDER: &str = "folder";
/// The conversation kind's name.
pub const CONVERSATION: &str = "conversation";

/// The kept subject for `folder`, pulled from `member`.
pub fn folder_subject(folder: &str, member: &str) -> KeptSubject {
    KeptSubject::new(FOLDER, format!("{folder}/{member}"), member)
}

/// The kept subject for `other`'s side of `conversation`.
pub fn conversation_subject(conversation: &str, other: &str) -> KeptSubject {
    KeptSubject::new(CONVERSATION, format!("{conversation}/{other}"), other)
}

/// A folder, pulled from each of its members: FILES, shared.
pub struct FolderKind;

impl KeptKind for FolderKind {
    fn kind(&self) -> &'static str {
        FOLDER
    }

    fn declaration_prefixes(&self, me: &str) -> Vec<String> {
        vec![app_paths::folder_members_prefix(APP_ID, me)]
    }

    /// Every member record: one subject per `(folder, member)`.
    fn declared(&self, port: &dyn HostPeer) -> Vec<Kept> {
        let me = port.peer_id();
        crate::members::list_members(port, &me)
            .into_iter()
            .map(|(folder, member)| Kept {
                subject: folder_subject(&folder, &member),
                declared_at: app_paths::folder_member_path(APP_ID, &me, &folder, &member),
            })
            .collect()
    }

    /// `KeptSync` is the folder's duty.
    fn pass(&self, _: &dyn HostPeer, _: &Kept, _: Trigger, _: f64) -> Option<LocalBoxFuture<'static, Status>> {
        None
    }
}

/// The other member's side of a conversation: CHAT, one owned leg per member. Declared by a
/// conversation keep (`B-333`), never by a share: *a share is not a keep* (DX §20-6).
pub struct ConversationKind;

impl KeptKind for ConversationKind {
    fn kind(&self) -> &'static str {
        CONVERSATION
    }

    fn declaration_prefixes(&self, me: &str) -> Vec<String> {
        vec![app_paths::conversation_keeps_prefix(APP_ID, me)]
    }

    /// Every `CONVERSATION_KEEP_TYPE` record at `conversation-keeps/{conversation}/{other}`.
    fn declared(&self, port: &dyn HostPeer) -> Vec<Kept> {
        let me = port.peer_id();
        let keeps = app_paths::conversation_keeps_prefix(APP_ID, &me);
        port.list(&keeps)
            .into_iter()
            .filter_map(|entry| {
                let (conversation, other) = entry.path.strip_prefix(&keeps)?.split_once('/')?;
                if conversation.is_empty() || conversation.contains('/') || other.is_empty() || other.contains('/') || other == me {
                    return None;
                }
                port.read(&entry.path)
                    .entity()
                    .is_some_and(|e| e.entity_type == CONVERSATION_KEEP_TYPE)
                    .then(|| Kept { subject: conversation_subject(conversation, other), declared_at: entry.path.clone() })
            })
            .collect()
    }

    /// The member's side, made current through the one entry point (`conversation_current`, step 2).
    fn pass(&self, port: &dyn HostPeer, kept: &Kept, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, Status>> {
        let (conversation, member) = kept.subject.id.split_once('/')?;
        crate::conversation_current::pass_over(port, conversation, member, kept.declared_at.clone(), trigger, now)
    }
}

/// The conversation and its other members, when `share` (decoded) is `me`'s share of that
/// conversation's messages: what kept a conversation before `B-333`, and what its one-shot migration
/// seeds keeps from. A public or self-only share names nobody.
pub fn conversation_shares(share: &Share, me: &str) -> Option<(String, Vec<String>)> {
    let ShareTarget::Prefix(target) = &share.target else { return None };
    let conversation = app_paths::conversation_of_messages_prefix(me, target)?;
    let Audience::Direct(members) = &share.audience else { return None };
    let others: Vec<String> = members.iter().filter(|m| m.grantee != me).map(|m| m.grantee.clone()).collect();
    (!others.is_empty()).then(|| (conversation.to_string(), others))
}
