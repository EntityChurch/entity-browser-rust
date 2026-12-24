//! ⭐ **The third producer: a folder shared with me** (toolset model §6a's share row, §6c).
//!
//! The operator, 12-18 (i): *"usually I have to go to file manager and then go to shared with me … to find out if
//! someone wanted to share something with me, which new users would probably never find."*
//!
//! **What it reads, and the mode** (`MODEL-DATA-EXCHANGE-AND-REACH` §2): a share is not delivered — it is a record
//! in the OWNER's tree that names us (`person_files::folders_shared_with`, the read *Shared with me* makes). So this is
//! *kept current* by observation: a person is asked **when they connect** (and at start-up, which is the first look
//! at who is connected) and again every [`ASK_EVERY_MS`] while connected. ⛔ **It never dials**: only a peer whose
//! liveness says *connected* is asked (the model's *a timer may observe; it does not dial*). Each ask carries one
//! renew (`folders_shared_with_renewing`: a share made after we connected is absent, not refused, without it).
//!
//! **What is news:** a folder not in this producer's mark for that owner (the tree's, so a reload does not re-tell
//! it), not already kept here (*Add to my files* — the person plainly knows), and with no record already standing.
//! ⭐ **Unlike chat, no mark is not quiet**: a share is an invitation waiting on the person, not history, so the first
//! answer from a peer tells every share not yet kept. **Retracted** when the owner answers without it (the share was
//! withdrawn); a refused or unanswered ask retracts nothing. One record per folder, keyed `{owner}.{folder}`, opening
//! Files at that folder through *Shared with me* (`Opens::WindowAt`, the Files window's `aim`).
//!
//! ⭐ **A room is asked in the same round** (`B-415`): after the folders, `entity_sdk_chat::room::rooms_shared_with` at
//! the same person, on the renew the folders' ask just made. A room is news by the same rule (not in the mark, not
//! already held here: a keep of that person in it); it is told as a CHAT notice, keyed `invite.{owner}.{room}`,
//! opening the Chat window aimed at the room (its `aim` joins it).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use super::{set_mark, Opens, Producer, Raise, Scan};
use crate::adapters::connectivity::peer_liveness::{self, LiveStatus};
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::base::notice_record::{self as rec, KIND_CHAT, KIND_SHARED_WITH_ME};
use crate::domain::files::person_files::{self, SharedFolder};
use entity_sdk_chat::room::{self, SharedRoom};
use entity_sdk_port::port::HostPeer;

/// How often a connected person is asked again, when nothing else asked. A connection is the main trigger; this
/// catches a share made while both stay connected. Each ask is a renew and a listing (`B-104`), so not often.
pub const ASK_EVERY_MS: f64 = 5.0 * 60.0 * 1000.0;

/// One owner's answer, waiting for the next look: the folders, or the refusal's kind.
type Landed = Vec<(String, Result<Vec<SharedFolder>, &'static str>)>;
/// One owner's answer about rooms (`B-415`).
type LandedRooms = Vec<(String, Result<Vec<SharedRoom>, &'static str>)>;

/// ⭐ **What one owner's answer tells the person** — pure, so its rule has its own test.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision<T = SharedFolder> {
    /// Folders (or rooms) to raise.
    pub raise: Vec<T>,
    /// Folder ids told before and no longer shared: retract their records.
    pub retract: Vec<String>,
    /// The mark to keep: every folder id this answer holds.
    pub mark: BTreeSet<String>,
}

/// `mark` is what was accounted for (`None`: never asked before); `kept` the folder ids this peer already keeps from
/// that owner.
pub fn decide(mark: Option<&BTreeSet<String>>, found: &[SharedFolder], kept: &BTreeSet<String>) -> Decision {
    decide_by(mark, found, |f| &f.folder_id, kept)
}

/// [`decide`] over anything with an id: a room is news by the folder's rule (`B-415`).
pub fn decide_by<T: Clone>(
    mark: Option<&BTreeSet<String>>,
    found: &[T],
    id: impl Fn(&T) -> &str,
    kept: &BTreeSet<String>,
) -> Decision<T> {
    let found: Vec<&T> = found.iter().filter(|f| rec::segment_ok(id(f))).collect();
    let now: BTreeSet<String> = found.iter().map(|f| id(f).to_string()).collect();
    let told = |i: &str| mark.is_some_and(|m| m.contains(i));
    Decision {
        raise: found.into_iter().filter(|f| !told(id(f)) && !kept.contains(id(f))).cloned().collect(),
        retract: mark.map(|m| m.difference(&now).cloned().collect()).unwrap_or_default(),
        mark: now,
    }
}

/// The record's key: one per folder.
pub fn key(owner: &str, folder_id: &str) -> String {
    format!("{owner}.{folder_id}")
}

/// A room invitation's record key (KIND_CHAT), and the key of the mark of what `owner` shared in rooms.
pub fn room_key(owner: &str, room: &str) -> String {
    format!("invite.{owner}.{room}")
}
fn rooms_mark(owner: &str) -> String {
    format!("rooms.{owner}")
}

#[derive(Default)]
pub struct SharedWithMe {
    /// Answers that came back since the last look.
    landed: Rc<RefCell<Landed>>,
    /// Answers about rooms (`B-415`).
    landed_rooms: Rc<RefCell<LandedRooms>>,
    /// Owners with an ask in flight — never two at once.
    asking: Rc<RefCell<HashSet<String>>>,
    /// The people connected at the last look: one not in it is asked now.
    connected: HashSet<String>,
    /// When every connected person was last asked.
    last_round_ms: Option<f64>,
    /// What has been accounted for per owner, as written this session (ahead of the tree while a write is in flight).
    marks: BTreeMap<String, BTreeSet<String>>,
    /// Vantages whose liveness is subscribed.
    watched: HashSet<String>,
}

impl SharedWithMe {
    fn watch(&mut self, peers: &Peers, watch: &mut WindowWatch) {
        for vantage in peers.peer_ids() {
            if self.watched.insert(vantage.clone()) {
                peers.watch_prefix(watch, &vantage, peer_liveness::peer_status_prefix(&vantage));
            }
        }
    }

    /// Ask `owner` what it shares with `me`; the answer lands for the next look.
    fn ask(&self, peers: &Peers, me: &str, owner: &str) {
        if !self.asking.borrow_mut().insert(owner.to_string()) {
            return;
        }
        let Some(d) = super::handle(peers, me) else {
            self.asking.borrow_mut().remove(owner);
            return;
        };
        let renew = peers.renew_peer(me, owner);
        let (me, owner) = (me.to_string(), owner.to_string());
        let (landed, asking, who) = (self.landed.clone(), self.asking.clone(), owner.clone());
        let rooms_landed = self.landed_rooms.clone();
        let (d2, owner2, me2) = (d.clone(), owner.clone(), me.clone());
        super::act(
            async move { person_files::folders_shared_with_renewing(&d, &owner, &me, renew).await },
            move |r| {
                landed.borrow_mut().push((who.clone(), r.map_err(|e| e.kind())));
                // The rooms after the folders: on the renew that ask just made (`B-415`).
                super::act(async move { room::rooms_shared_with(&d2, &owner2, &me2).await }, move |r| {
                    asking.borrow_mut().remove(&who);
                    rooms_landed.borrow_mut().push((who, r.map_err(|e| e.kind())));
                });
            },
        );
    }

    /// Tell the person what one owner's answer holds.
    fn land(&mut self, cx: &Scan<'_>, me: &str, owner: &str, found: &[SharedFolder]) {
        let (peers, system) = (cx.peers, cx.system);
        let Some(mark_path) = rec::mark_path(system, KIND_SHARED_WITH_ME, owner) else { return };
        let mark = self
            .marks
            .get(owner)
            .cloned()
            .or_else(|| peers.get_entity(system, &mark_path).as_ref().and_then(rec::mark_from_entity));
        let kept: BTreeSet<String> = crate::domain::files::folder_sync::members(peers, me)
            .into_iter()
            .filter(|(_, remote)| remote == owner)
            .map(|(id, _)| id)
            .collect();
        let d = decide(mark.as_ref(), found, &kept);
        for id in &d.retract {
            cx.retract(KIND_SHARED_WITH_ME, &key(owner, id));
        }
        let who = crate::shell::views::display_name(peers, owner);
        for f in &d.raise {
            let k = key(owner, &f.folder_id);
            // A record already standing was told before a mark could say so (a reload's first read): not again.
            if super::read_one(peers, system, KIND_SHARED_WITH_ME, &k).is_some() {
                continue;
            }
            let at = crate::base::entity_ref::EntityRef::live(
                owner,
                format!("{}/{}", crate::shell::views::files::FOLDER_SEGMENT, f.folder_id),
            );
            let Ok(at) = at.to_uri() else { continue };
            tracing::info!(owner, folder = %f.folder_id, "notices: a folder was shared with me");
            cx.raise(Raise {
                kind: KIND_SHARED_WITH_ME.into(),
                key: k,
                title: crate::i18n::t("notice.shared_with_me.title", &[("who", &who), ("folder", &f.label)]),
                body: crate::i18n::t(
                    if f.versions { "notice.shared_with_me.body_edit" } else { "notice.shared_with_me.body_view" },
                    &[],
                ),
                opens: Opens::WindowAt { window: crate::shell::views::files::TYPE_NAME.into(), at },
                count: 1,
                seen: false,
            });
        }
        if mark.as_ref() != Some(&d.mark) {
            self.marks.insert(owner.to_string(), d.mark.clone());
            set_mark(peers, system, KIND_SHARED_WITH_ME, owner.to_string(), d.mark);
        }
    }

    /// Tell the person which rooms one owner's answer invites them to (`B-415`).
    fn land_rooms(&mut self, cx: &Scan<'_>, me: &str, owner: &str, found: &[SharedRoom]) {
        let (peers, system) = (cx.peers, cx.system);
        let mark_key = rooms_mark(owner);
        let Some(mark_path) = rec::mark_path(system, KIND_SHARED_WITH_ME, &mark_key) else { return };
        let mark = self
            .marks
            .get(&mark_key)
            .cloned()
            .or_else(|| peers.get_entity(system, &mark_path).as_ref().and_then(rec::mark_from_entity));
        // Held here already: this peer keeps that person in the room (it was opened, or made, here).
        let port = peers.folder_peer(me);
        let held: BTreeSet<String> = found
            .iter()
            .filter(|r| {
                port.hash_at(&entity_sdk_chat::keep::keep_path(me, &r.conversation_id, owner)).is_some()
            })
            .map(|r| r.conversation_id.clone())
            .collect();
        let d = decide_by(mark.as_ref(), found, |r| &r.conversation_id, &held);
        for id in &d.retract {
            cx.retract(KIND_CHAT, &room_key(owner, id));
        }
        let who = crate::shell::views::display_name(peers, owner);
        for r in &d.raise {
            let k = room_key(owner, &r.conversation_id);
            if super::read_one(peers, system, KIND_CHAT, &k).is_some() {
                continue;
            }
            let at = crate::base::entity_ref::EntityRef::live(
                owner,
                format!("{}/{}", crate::shell::views::chat::ROOM_SEGMENT, r.conversation_id),
            );
            let Ok(at) = at.to_uri() else { continue };
            let name = r.room.title.clone().unwrap_or_else(|| crate::i18n::t("chat.a_group", &[]));
            tracing::info!(owner, room = %r.conversation_id, "notices: a room was shared with me");
            cx.raise(Raise {
                kind: KIND_CHAT.into(),
                key: k,
                title: crate::i18n::t("notice.chat.invited.title", &[("who", &who), ("room", &name)]),
                body: crate::i18n::t("notice.chat.invited.body", &[]),
                opens: Opens::WindowAt { window: crate::shell::views::chat::TYPE_NAME.into(), at },
                count: 1,
                seen: false,
            });
        }
        if mark.as_ref() != Some(&d.mark) {
            self.marks.insert(mark_key.clone(), d.mark.clone());
            set_mark(peers, system, KIND_SHARED_WITH_ME, mark_key, d.mark);
        }
    }
}

impl Producer for SharedWithMe {
    fn name(&self) -> &'static str {
        KIND_SHARED_WITH_ME
    }

    fn start(&mut self, peers: &Peers, system: &str, watch: &mut WindowWatch) {
        self.watch(peers, watch);
        // `people` reads the connections list; `members` what this peer keeps (D27, the Worker arm).
        let connections = crate::app_paths::connections_prefix(crate::app_paths::APP_ID, system);
        peers.watch_prefix(watch, system, connections);
        let me = peers.primary_peer_id().to_string();
        peers.watch_prefix(watch, &me, crate::domain::files::folder_sync::members_prefix(&me));
        // What a room's *already held* reads: the keeps (`B-415`).
        peers.watch_prefix(
            watch,
            &me,
            entity_sdk_convention::app_paths::conversation_keeps_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, &me),
        );
    }

    fn scan(&mut self, cx: &mut Scan<'_>) {
        self.watch(cx.peers, cx.watch);
        let me = cx.peers.primary_peer_id().to_string();
        let landed: Landed = std::mem::take(&mut *self.landed.borrow_mut());
        for (owner, answer) in landed {
            match answer {
                Ok(found) if rec::segment_ok(&owner) => self.land(cx, &me, &owner, &found),
                Ok(_) => {}
                // D13: said, and nothing retracted — a refusal is not *nothing is shared*.
                Err(kind) => tracing::debug!(owner = %owner, kind, "notices: shared-with-me ask did not answer"),
            }
        }
        let landed_rooms: LandedRooms = std::mem::take(&mut *self.landed_rooms.borrow_mut());
        for (owner, answer) in landed_rooms {
            match answer {
                Ok(found) if rec::segment_ok(&owner) => self.land_rooms(cx, &me, &owner, &found),
                Ok(_) => {}
                Err(kind) => tracing::debug!(owner = %owner, kind, "notices: shared-rooms ask did not answer"),
            }
        }

        let live: HashSet<String> = peer_liveness::read_peer_liveness_all(cx.peers)
            .into_iter()
            .filter(|r| r.status == LiveStatus::Connected)
            .map(|r| r.remote_pid)
            .collect();
        let people: HashSet<String> = crate::shell::views::files::shared::people(cx.peers, &me)
            .into_iter()
            .filter(|p| live.contains(p))
            .collect();
        let now = crate::base::clock::now_ms();
        let round = self.last_round_ms.is_none_or(|at| now - at >= ASK_EVERY_MS);
        if round {
            self.last_round_ms = Some(now);
        }
        for owner in &people {
            if round || !self.connected.contains(owner) {
                self.ask(cx.peers, &me, owner);
            }
        }
        self.connected = people;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, versions: bool) -> SharedFolder {
        SharedFolder { owner: "A".into(), folder_id: id.into(), label: id.to_uppercase(), versions, unsettled: false }
    }

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_share_not_told_and_not_kept_is_news_and_a_withdrawn_one_is_retracted() {
        let found = [folder("f1", true), folder("f2", false), folder("f3", false)];
        // Never asked: every share not kept is news (an invitation is not history).
        let d = decide(None, &found, &set(&["f3"]));
        assert_eq!(d.raise.iter().map(|f| f.folder_id.as_str()).collect::<Vec<_>>(), ["f1", "f2"]);
        assert!(d.retract.is_empty());
        assert_eq!(d.mark, set(&["f1", "f2", "f3"]), "the mark holds what was found, kept or not");

        // Asked again, the same answer: nothing.
        let again = decide(Some(&d.mark), &found, &set(&[]));
        assert!(again.raise.is_empty() && again.retract.is_empty());

        // A new share, and f2 withdrawn.
        let d2 = decide(Some(&d.mark), &[folder("f1", true), folder("f3", false), folder("f4", true)], &set(&[]));
        assert_eq!(d2.raise.iter().map(|f| f.folder_id.as_str()).collect::<Vec<_>>(), ["f4"]);
        assert_eq!(d2.retract, ["f2"]);
        assert_eq!(d2.mark, set(&["f1", "f3", "f4"]));

        // An id that cannot be a key is neither told nor marked.
        let odd = decide(None, &[folder("a/b", false)], &set(&[]));
        assert!(odd.raise.is_empty() && odd.mark.is_empty());
    }
}
