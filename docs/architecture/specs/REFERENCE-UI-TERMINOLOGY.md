# REFERENCE — UI Terminology & Copy Style

Canonical words and copy rules for every user-facing string in entity-browser-rust.
**Check here before you name a window, write a label, or word a message** — so we
say the same thing the same way everywhere, and so 30 translations aren't built on
incoherent English. Established 2026-07-19 during the i18n coverage audit
(`docs/plans/AUDIT-I18N-COVERAGE-GAP-2026-07-19.md`), which found ~500 user-facing
strings and the inconsistencies catalogued at the end of this file.

Authoritative for wording. Design/layout rules live in `REFERENCE-UI-DESIGN.md`;
theming in `REFERENCE-THEMING.md`; the i18n mechanics in `DESIGN-I18N-L10N.md`.

---

## 1. Core concept glossary (the words that carry meaning)

| Term | Means | NOT |
|---|---|---|
| **peer** | An entity-system node — a software identity that owns a tree and routes dispatch. Local or remote. | a machine (that's a *device*) |
| **device** | A physical remote machine you pair and connect to. Hardware. | a peer (a device *hosts* peers) |
| **System peer** | The in-app kernel/system entity node (governs auth, share). | the native process |
| **System backend** | The native desktop process + its on-disk store, linked to the System peer over IPC. | the System peer |
| **site** | A content-addressed collection of pages, browsable in Site Mode. | a page |
| **page** | One content entity within a site. | a site |
| **article** | One Knowledge Base entry. | a page (KB uses *article*) |
| **grant** | The authorization record a device holds (what it may do). | the act (that's *authorize*) |
| **authorize** | The action that creates a grant. | the record (that's a *grant*) |
| **share** | The folder/tree a peer exposes for a connected device to browse & pull. | — |

**Peer vs device — the rule:** a user *pairs* and *connects* to **devices**; the
system *routes to* and *acts as* **peers**. "A remote **peer** called this
**device**" is correct — the software identity (peer) reached the hardware (device).

**Peer kinds** (the create-peer picker) — keep the badge/description pairing and the
parallel structure:

| Badge | Full description | Storage |
|---|---|---|
| This tab · temporary | Main thread of this tab, in-memory. Temporary — cleared when you reload. | — |
| This tab · saved | Main thread of this tab, saved to IndexedDB. Survives reload. | IndexedDB |
| Background · temporary | A background Web Worker, in-memory. Temporary — cleared when you reload. | — |
| Background · saved | A background Web Worker, saved to OPFS. Survives reload. | OPFS |
| Native app · saved | A separate native desktop process with its own on-disk store. Saved. | SQLite |

> User-facing arm words are **"this tab"** (main thread) and **"background"** (Web
> Worker) and **"native app"** (desktop). `Direct` / `Worker` are *internal* arm
> names — don't surface them to end users.

---

## 2. Canonical window names (Title Case — proper names)

Source of truth: `window_registry::window_groups()`. These are keyed
`window.<slug>` and localized via `i18n::window_title`. **Never invent a variant.**

- **Apps & Content:** Games · Apps · Site Browser · Site Creator · Knowledge Base
- **System** (12-13 (k), `DESIGN-2026-12-13-k` §4): Native peer · Connections · Permissions (type key *Sharing*) · Files ·
  File Transfer · Settings
- **Advanced:** System Monitor · Storage · Access Log · Key Manager · Registry Browser · Peers ·
  Keybinds · Theme Editor
- **Developer:** Entity Tree · Shell · Execute Console · Query Console · Event Log ·
  Chain Trace · Path Tap · Wire Recorder · Content Stream

---

## 3. Copy style rules

1. **Casing.** *Title Case* only for window titles and proper nouns (Site Mode).
   **Sentence case** for everything else — buttons, section headers, labels, hints,
   messages. ("Save page", "Add peer", "New article", "Refresh disk usage".)
2. **Ellipsis is `…` (U+2026), never `...`.** In-progress states: "Loading…",
   "Scanning…", "Starting camera…".
3. **Create verbs:**
   - **New X** — the affordance that *starts* creating a top-level item (opens a
     form/editor): New site, New article, New theme.
   - **Create X** / **Save** — the button that *commits* it.
   - **Add X** — insert into an existing collection (no creation form): Add peer,
     Add page, Add folder.
4. **Plurals go through a plural message key — never `(s)` or `capabilit{}`.**
   English has plural rules too; use `peer.count`-style keys so every language
   (incl. English) inflects correctly. (`{} peer(s)` → reuse `peer.count`.)
5. **Acronyms are kept verbatim, untranslated, in every language:** IndexedDB,
   OPFS, SQLite, IDB, QR, URI, JSON, DOM, HTML, WASM. You don't translate "OPFS".
6. **Voice:** second person, active, present. "your peers", "this device". A
   control says exactly what it does ("Publish" → toast "Published").
7. **Errors** state what went wrong and the way forward, no apology, no vagueness:
   "Couldn't reach peer '{}' — no route is registered for it." Keep them
   translatable (a user hitting an unreadable error in the wrong language is worse
   than the error).
8. **Dev-facing exceptions stay English** (not translated): shell/console command
   output, value-type renderings, internal `{e:?}` diagnostics, the crash overlay,
   the pre-WASM recovery page. Mark them `// i18n-ignore`.

---

## 4. Coherency defects found (fix during extraction)

The audit surfaced these inconsistencies. Fix each as its string is routed through
`t()` (unless already fixed — see §5):

- **Casing:** `New Article` / `Edit Article` (KB editor headers) → sentence case
  `New article` / `Edit article`, matching `+ New article`.
- **Create verbs:** confirm each site/page/theme flow follows §3.3 (New = open,
  Create/Save = commit, Add = insert). `New site` (disclosure) + `Create site`
  (submit) is correct under the rule; leave it.
- **Ad-hoc plurals → plural keys:** `{} peer(s)` (peer-mgmt, system-peers) reuse
  `peer.count`; `1 boot + {} dedicated worker(s)` needs a `worker.count` key;
  `{} — {} capabilit{} observed` needs a `capability.count` key.
- **Acronym casing:** always `IndexedDB`, `OPFS`, `SQLite` (not `Opfs`, `Sqlite`).

---

## 5. Fixed in this pass

- **Ellipsis normalized** across the `scanner.*` keys (`...` → `…`) in `EN` and all
  30 overlays — a shipped inconsistency (the rest of the catalog already used `…`).

---

## 6. Files — the words a person sees

⭐ **Settled with the operator 2026-11-30, and deliberately provisional**. The vocabulary is still
being researched, so each word is **one catalog key**. Changing a name is then a one-string edit,
never a sweep. What is open is marked **open**, so nobody reads a placeholder as a decision.

### 6.1 The window and its places

| Word | Key | Means | Never |
|---|---|---|---|
| **File Manager** | `window.files` | The window. It *holds* places; it is not one. | the name of a place |
| **Files Hub** | `files.place_hub` | The person's own files on this device: their top-level folder and the folders beside it. | *my files*, *your files* (other products use them, with other meanings) |
| **Shared with me** | `files.place_shared_with_me` | Folders other peers have shared with this one, read from them live | — |
| **Kept by apps** · **Saves** · **Working files** · **Offered** | `files.place_*` | The app-storage places (under *App storage* in the sidebar) | — |

⛔ **A sentence that names the Files Hub takes it as `{place}`, filled from `files.place_hub`.** It
is not written into the sentence (*"Add to {place}"*, *"Save a copy to {place}"*), so renaming the
place renames every sentence. Pinned: `files.add_to_my_files`, `files.save_copy`,
`files.added_here`, `files.keeping`, `files.keep_failed`, `files.keep_live_only`.
*Their files* in `files.role_edit_set` is the **other** person's place and stays generic.

### 6.2 Acts on a file

| Word | Key | Where the bytes go |
|---|---|---|
| **Download** | `filetransfer.save_to_device` | Out of the browser, onto the device's own file system (the browser's download) |
| **Add to {place}** | `files.add_to_my_files` | A *Can edit* shared folder joins the Files Hub, kept in sync both ways |
| **Save a copy to {place}** | `files.save_copy` | A *Can view* folder is copied into the Files Hub, frozen |
| **Download all (.zip)** · **Download save file** | `files.export_zip` · `files.download_save` | Out to the device, as one archive or one save file |

**Decided 2026-12-01 (operator): *Download* is the one word for bytes leaving the browser.** *Save to
this device* was retired because *this device* also named our own storage (*Kept by apps — only on
this device*, *Remove {name} from this device?*), so one phrase meant two places, and a person read
"save to this device" as a save into the app. The rule, in both directions:

- **Out of the browser, onto the device's own files** → *Download* (`filetransfer.save_to_device`,
  `files.downloaded`, `files.exported`, `filetransfer.save_failed`, the zip and save-file exports).
  The notice says *outside the browser* once, where the act completes.
- **Into the browser from the device's own files** → *…from this device* (`files.add_file`,
  `appfs.from_device`): the OS file chooser opens, so the place is self-evident.
- **Our own storage** is never *this device*: it is *here*, *your files* or a place's name
  (`filetransfer.kept_title`, `filetransfer.kept_moved`, `files.confirm_remove`, `files.removed_kept`).

The key name `filetransfer.save_to_device` is kept (keys are not copy).

### 6.3 Sharing a folder

| Word | Key | Means |
|---|---|---|
| **Share** | `files.share_folder` | Invite one person to a folder, with a role |
| **Can view** · **Can edit** | `files.role_view` · `files.role_edit` | A role is one person's. *Can edit* syncs both ways; *Can view* reads live and can save a copy |
| **Syncs with {names}** | `files.synced_with` | Under a folder in the list: the *Can edit* people it syncs with (never *Shared with*, which would include viewers) |
| **People** | `files.people` | The sharing panel's list: **one row per person**, with who they are to the folder, their sync line and the one act (`B-232` item 5) |
| **Shared it with you** | `files.shared_with_you` | The row of the person who shared this folder with you |
| **In sync since {when}** · **Couldn’t reach them since {when}** | `files.sync_row_*` | A person's sync line, **on their row**, so it does not repeat their name. *Every file is on this peer* (`files.sync_all_here`) and *Not here yet* are the folder's facts, said once above the rows |
| **Stop sharing** | `sharing.stop_sharing` | On one person's row: **that person's** access ends |
| **Stop sharing with everyone** | `files.stop_sharing_everyone` | On a synced folder **you** made, and on a folder's row in the Sharing window: everyone's access ends at once, viewers too |
| **Leave** | `files.leave` | On a folder **someone shared with you**: you stop syncing; the files stay in the Files Hub |
| **{folder} · {n} items** | `files.sharing_title` | The sharing panel's title: **it always names the folder it shares** |
| **Share {folder}** | `files.share_hub_yes` | The Files Hub itself is shared only after a yes. The question says it is *the files at its top*, because the folders beside them are shared one by one (`files.share_hub_confirm`) |
| **Make it a folder of its own** | `files.lift_dir` | A directory at the Files Hub's top becomes a folder, so it can be shared by itself. It is then shared with **nobody** until shared, and says so (`files.lifted`) |
| **Offer to peers** | `filetransfer.offer_to_peers` | One file, to every connected peer — **kept for now** beside folder sharing (operator, 11-30) |

### 6.4 Open, and across products

- **entity-apps names the same place differently** (*browser files*), and the two products run on
  one system. A shared vocabulary is a later conversation with them. Until then this section is
  ours and is not a contract.
- A person is named by **their name** wherever one is known (`views::display_name`), never by a
  peer id in a sentence. The Sharing window does too (`B-232` item 6), with the id on hover. A
  person who reads as a short id has **Name them** (`files.name_person`) on their row: the name is
  the person's own, *"Only you see this name"* (`files.name_person_ask`), and every surface that
  calls `display_name` reads it (item 7).
