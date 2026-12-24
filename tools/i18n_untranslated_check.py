#!/usr/bin/env python3
"""i18n-untranslated — the CONTENT half of the locale gate.

WHY THIS EXISTS, AND IT IS THIS REPO'S MOST REPEATED SHAPE IN A NEW PLACE.
`i18n_locale_check.py` reports *"30 locales x 701 keys ... parity, slots, plural
categories, script all clean"* — and every one of those is STRUCTURE. It cannot
see a value that is simply the English string sitting in `ja.json`. Measured
2026-08-23: **51 keys were verbatim English in all 13 non-Latin-script locales**
(the whole Registry Browser window, all of Chat's empty/prompt/placeholder text,
the site-directory verification sublines, the app-host failure messages) while
that line printed "all clean".

Note especially that the existing check's "script" rule is a HOMOGLYPH rule --
no Cyrillic/Greek letters inside a *Latin* locale. It runs in the opposite
direction to this one and gives no coverage here at all. A check that validates
structure reads as a check that validates content, and the gap is invisible for
exactly as long as every string happens to be translated.

WHAT IT CHECKS. For a locale written in a non-Latin script, a translated value
contains at least one character of that script. A value with none is either
untranslated or a technical token. That is a cheap, deterministic proxy and it
is the only one available without a translator in the loop.

WHAT IT CANNOT CHECK, STATED RATHER THAN DISCOVERED: **the 17 Latin-script
locales.** "Status" is legitimately "Status" in Dutch, "Token" is "Token" in
German. There is no mechanical signal separating a good cognate from a skipped
string, so this tool does not look, and a green run says NOTHING about de/nl/fr/
es/... Do not read it as full coverage.

MECHANISM: **an explicit allowlist, and the target is 0.** It shipped as a
baseline count (the ui-lint / i18n-lint idiom) because the backlog was 668 and a
ratchet was the only way to stop it growing. The backlog was then translated --
668 -> 0 outside the list below -- and a count carrying 78 anonymous survivors
is a number nobody can review, so the list is now by KEY WITH A REASON, exactly
as the previous version's docstring said to do once this point was reached.

Two properties this buys over the count, both of which the count could not have:

  * a NEW untranslated string fails immediately, in the locale it landed in --
    no baseline to absorb it, and no way to "ratchet" past it.
  * a STALE exemption fails too. An allowlisted key that is translated
    everywhere (or no longer exists) is reported as unused and must be deleted,
    so the list cannot quietly rot into a second baseline.

  something failed -> translate the key in all 30 locales, or -- if it is
                      genuinely a proper noun -- add it to ALLOWLIST with the
                      reason, in the same commit.
"""

from __future__ import annotations

import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LOCALES = ROOT / "locales"

# Keys whose value is a proper noun and stays in Latin script in every locale.
# Each entry is a reviewable decision, not a tolerated count. Adding one is a
# translation-policy choice; making the list longer to get to green is the
# failure mode it exists to prevent.
ALLOWLIST: dict[str, str] = {
    # No words at all: two placeholders around a separator, the same in every script.
    "files.compare_file": "a format with no words ({name} · {size}), identical in every locale",
    # ⛔ DEBT, not a policy: the operator's 2026-11-11 ruling — new strings ship
    # English-only until the release, and the drift baseline marks them
    # `stale`. Translate and DELETE these entries at the release sweep.
    "saves.import_unattributed": "English-only until release (operator ruling 2026-11-11, S-1)",
    "files.sync_share_first": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.role_view": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.role_edit": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.roles_note": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.role_edit_set": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.role_view_set": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.col_access": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.add_to_my_files": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.name_person": "English-only until release (operator ruling 2026-11-11; B-232 names for people)",
    "files.name_person_ask": "English-only until release (operator ruling 2026-11-11; B-232 names for people)",
    "files.lift_dir": "English-only until release (operator ruling 2026-11-11; B-232 a directory becomes a folder)",
    "files.lifted": "English-only until release (operator ruling 2026-11-11; B-232 a directory becomes a folder)",
    "files.lift_failed": "English-only until release (operator ruling 2026-11-11; B-232 a directory becomes a folder)",
    "files.sync_row_none": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_current": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_current_since": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_away": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_away_since": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_refused": "English-only until release (operator ruling 2026-11-11; AUDIT-2026-11-30-c W1)",
    "files.sync_row_gone": "English-only until release (operator ruling 2026-11-11; AUDIT-2026-11-30-c W1)",
    "files.sync_row_failed": "English-only until release (operator ruling 2026-11-11; AUDIT-2026-11-30-c W1)",
    "deviceauth.connected": "English-only until release (operator ruling 2026-11-11; REFERENCE-CONNECTIONS-UI §5)",
    "filetransfer.not_shared": "English-only until release (operator ruling 2026-11-11; REFERENCE-CONNECTIONS-UI §5)",
    "peerconn.connect_someone_else": "English-only until release (operator ruling 2026-11-11; B-234 hand notes)",
    "peerconn.find_ended": "English-only until release (operator ruling 2026-11-11; B-234 hand notes)",
    "peerconn.find_ready": "English-only until release (operator ruling 2026-11-11; B-234 hand notes)",
    "peerconn.meet_found_col": "English-only until release (operator ruling 2026-11-11; B-234 hand notes)",
    "peerconn.meet_found_hint": "English-only until release (operator ruling 2026-11-11; B-234 hand notes)",
    "peerconn.trying": "English-only until release (operator ruling 2026-11-11; 12-18 connections hand run)",
    "peerconn.last_try_answered": "English-only until release (operator ruling 2026-11-11; 12-18 connections hand run)",
    "peerconn.last_try_unanswered": "English-only until release (operator ruling 2026-11-11; 12-18 connections hand run)",
    "peerconn.last_try_unknown": "English-only until release (operator ruling 2026-11-11; 12-18 connections hand run)",
    "peerconn.last_try_connected": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_open": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_title": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_does": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_keeps_name": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_keeps_shares": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_connected": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.forget_confirm": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.node_serves": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.serves_rendezvous": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.serves_reflector_node": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.serves_reflector_typed": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.serves_no_reflector": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.serves_relay": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.serves_no_relay": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "mypeers.empty": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.kind_computer": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.kind_browser": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.kind_not_known": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.showing": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.computer_stays": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.computer_offers": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.serves_disk": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.serves_terminal": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.serves_builds": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.serves_meeting_point": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.serves_keeps_folders": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.browser_comes_and_goes": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.not_asked": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.access_manage": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.access_shares_only": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.access_none": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.note_browser": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.note_not_managed": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "mypeers.note_not_known": "English-only until release (operator ruling 2026-11-11; 12-21 My Peers, B-422)",
    "peerconn.class_native": "English-only until release (operator ruling 2026-11-11; 12-21 Connections class mark, B-422)",
    "peerconn.class_browser": "English-only until release (operator ruling 2026-11-11; 12-21 Connections class mark, B-422)",
    "peerconn.node_edit_title": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.node_edit_ice_help": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "peerconn.node_edit_ice_help_none": "English-only until release (operator ruling 2026-11-11; 12-19 Connections screen, B-411)",
    "registry.lookup_btn": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_by_peer_id": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_found": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_key": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_label": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_names": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_names_none": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_names_partial": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_no_document": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_not_address": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_ph": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_root_failed": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_running": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_unheard": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "registry.lookup_unreadable": "English-only until release (operator ruling 2026-11-11; 12-19 registry by address, B-412)",
    "peerconn.connector_deleted_in_use": "English-only until release (operator ruling 2026-11-11; 12-19 Delete says the node is still in use, B-411)",
    "chat.reach_no_reflector": "English-only until release (operator ruling 2026-11-11; 12-18 reworded: it said what to add, not what happened)",
    "peerconn.meet_no_node": "English-only until release (operator ruling 2026-11-11; 12-18 reworded: late arming retired its reload)",
    "peerconn.by_address_only": "English-only until release (operator ruling 2026-11-11; B-234 hand notes)",
    "peerconn.requests": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.requests_hint": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.request_checking": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.sees_nothing": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.share": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.ignore": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.peer_short": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.desktop_app": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.this_tab": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.known_peers": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.sees_nothing_yet": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.earlier": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.earlier_hint": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.not_connected": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.this_desktop": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.this_window": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.not_named": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_title": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_before_share": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_ask": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_needed": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_placeholder": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_and_share": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.name_save": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.share_title": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.share_next": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.open_files": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "peerconn.setup": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "btn.done": "English-only until release (operator ruling 2026-11-11; B-234 Connections window)",
    "files.sync_row_missing": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_waiting": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_row_unversioned": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sync_all_here": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.people": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.shared_with_you": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.stop_sharing_everyone": "English-only until release (operator ruling 2026-11-11; B-232 one row per person)",
    "files.sharing_inside": "English-only until release (operator ruling 2026-11-11; 11-30 sharing scope)",
    "files.sharing_manage": "English-only until release (operator ruling 2026-11-11; 11-30 sharing scope)",
    "files.share_hub_confirm": "English-only until release (operator ruling 2026-11-11; 11-30 sharing scope)",
    "files.share_hub_yes": "English-only until release (operator ruling 2026-11-11; 11-30 sharing scope)",
    "files.sharing_title": "a format with no words ({folder} · {count}), identical in every locale",
    "files.added_here": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.save_copy": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.save_copy_note": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.copy_saving": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.copy_saved": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.copy_partial": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.copy_short": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.copy_failed": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.page_prev": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.page_next": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.page_of": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.synced_with": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.leave": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.hint_hub": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.hint_app_files": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "files.hint_workspace": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "filetransfer.keep_selected": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-227)",
    "sharing.who_with_role": "a format with no words ({name} · {role}), identical in every locale",
    "files.keep_live_only": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.keeping": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.keep_failed": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.sync_now": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.syncing": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.kept_status_unversioned": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-214)",
    "files.kept_status_missing": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.sync_current": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.sync_kept_not_current": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.sync_missing": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.sync_missing_why": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-225)",
    "files.sync_not_landed": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-225)",
    "files.sync_not_landed_bare": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-225)",
    "files.sync_incomplete": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-225)",
    "files.upload_also_failed": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-228)",
    "files.upload_also_failed_more": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-228)",
    "files.read_changed": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-228)",
    "files.read_failed": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-228)",
    "files.sync_conflicts": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.conflict_row": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.row_conflict": "English-only until release (operator ruling 2026-11-11, B-122 keep; B-372)",
    "files.conflict_keep_ours": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.conflict_keep_theirs": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.conflict_settled": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "files.conflict_failed": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    "appfs.pick_folder": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.pick_open": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.pick_save": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.reach_write": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.reach_read": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.choose_folder": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.save_here": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.replace": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "appfs.not_this_kind": "English-only until release (operator ruling 2026-11-11, B-56 x-fs picker)",
    "files.stopped_keeping": "English-only until release (operator ruling 2026-11-11, B-122 keep)",
    # `src/base/i18n.rs` already states this policy where the themes are declared:
    # the descriptive words are translated, the scheme proper nouns name a
    # specific published palette and stay as written, the way a typeface would.
    "theme.nord": "published palette name — a proper noun, like a typeface",
    "theme.dracula": "published palette name — a proper noun, like a typeface",
    "theme.monokai": "published palette name — a proper noun, like a typeface",
    # Web platform API names. Rendered as the identifier a user would search
    # for; transliterating them would make the storage row unsearchable.
    "peerdisplay.storage_opfs": "web API name (Origin Private File System)",
    "peerdisplay.storage_indexeddb": "web API name",
    # "Markdown — {page}": a file-format proper noun plus a slot. There is no
    # prose in it to translate.
    "siteeditor.markdown_label": "file-format proper noun plus a slot",
    # "{window} · {app}": two slots and a separator. Nothing in it is a word.
    "palette.running_title": "two slots and a separator — no text to translate",
    # "{label} ({count})": a filter option, a slot and a count in brackets.
    "apps.filter.counted": "a slot and a count in brackets — no text to translate",
    # "+{n}": how many more words a card carries — a sign and a slot.
    # "{ms} ms": a slot plus the SI symbol for millisecond, which is written
    # `ms` in Greek too. The locales that DO carry a native form (мс, ミリ秒,
    # 毫秒, مللي ثانية …) use it because that is their convention, not because
    # this string has prose in it. Same call `file_offer::human_bytes` already
    # makes for B/KB/MB: a unit symbol is language-neutral.
}

# Codepoint ranges that count as "this locale's own script". A locale absent
# from this table is Latin-script and is deliberately NOT checked -- see the
# module docstring; a cognate is indistinguishable from a skipped string.
SCRIPTS: dict[str, tuple[tuple[int, int], ...]] = {
    "ar": ((0x0600, 0x06FF),),
    "fa": ((0x0600, 0x06FF),),
    "ur": ((0x0600, 0x06FF),),
    "he": ((0x0590, 0x05FF),),
    "el": ((0x0370, 0x03FF),),
    "ru": ((0x0400, 0x04FF),),
    "uk": ((0x0400, 0x04FF),),
    "hi": ((0x0900, 0x097F),),
    "bn": ((0x0980, 0x09FF),),
    "th": ((0x0E00, 0x0E7F),),
    # Japanese: kana OR han. A kana-free han-only string is legitimate.
    "ja": ((0x3040, 0x30FF), (0x4E00, 0x9FFF)),
    # Korean: precomposed hangul syllables or conjoining jamo.
    "ko": ((0xAC00, 0xD7AF), (0x1100, 0x11FF)),
    "zh": ((0x4E00, 0x9FFF),),
}


def has_native_script(text: str, locale: str) -> bool:
    ranges = SCRIPTS[locale]
    return any(any(lo <= ord(ch) <= hi for lo, hi in ranges) for ch in text)


def values_of(entry: object) -> list[str]:
    """A catalog value is a string, or a plural map of them."""
    if isinstance(entry, str):
        return [entry]
    if isinstance(entry, dict):
        return [v for v in entry.values() if isinstance(v, str)]
    return []


def scan() -> dict[str, list[str]]:
    """locale -> sorted keys whose value carries no character of its script.

    The allowlist is NOT applied here: `main` needs the raw set to tell a live
    exemption from a stale one.
    """
    found: dict[str, list[str]] = {}
    for path in sorted(LOCALES.glob("*.json")):
        locale = path.stem
        if locale not in SCRIPTS:
            continue
        catalog = json.loads(path.read_text(encoding="utf-8"))
        offenders = []
        for key, entry in sorted(catalog.items()):
            text = " ".join(values_of(entry)).strip()
            if text and not has_native_script(text, locale):
                offenders.append(key)
        found[locale] = offenders
    return found


def main() -> int:
    found = scan()
    if not found:
        print("i18n-untranslated: no non-Latin-script locales found", file=sys.stderr)
        return 1

    # A key still carrying English somewhere, that nobody has justified.
    untranslated = {
        loc: [k for k in keys if k not in ALLOWLIST] for loc, keys in found.items()
    }
    untranslated = {loc: keys for loc, keys in untranslated.items() if keys}

    # An exemption nobody needs any more. Left alone, the list becomes the
    # baseline it replaced -- a pile of entries no one rechecks.
    exercised = set().union(*found.values()) if found else set()
    stale = sorted(set(ALLOWLIST) - exercised)

    if untranslated or stale:
        print("i18n-untranslated: FAILED")
        for loc, keys in sorted(untranslated.items()):
            print(f"\n  {loc} — {len(keys)} untranslated:")
            for k in keys:
                print(f"    {k}")
        if stale:
            print("\n  allowlisted but translated everywhere (delete the entry):")
            for k in stale:
                print(f"    {k}  — {ALLOWLIST[k]}")
        if untranslated:
            print(
                "\n  Translate the key in all 30 locales, or — if it is genuinely a"
                "\n  proper noun — add it to ALLOWLIST with its reason, same commit."
            )
        return 1

    print(
        f"i18n-untranslated: OK — every value in the {len(found)} non-Latin-script "
        f"locales carries its own script, except {len(ALLOWLIST)} allowlisted proper "
        f"nouns. NOTE: the 17 Latin-script locales are not checked — a cognate is "
        f"indistinguishable from a skipped string."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
