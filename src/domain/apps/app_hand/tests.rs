//! The hand's gates, ported from entity-apps' `test/hand.test.js` (sections 2
//! *the broker* and the manifest gates) where a host-side rule is decidable
//! without a browser — routing, matching, validation, the queue, one answer,
//! the drops — plus the record's own round trip and the host's word for a file.
//! Their `CATALOG` fixture is reproduced as [`catalog`].

use super::*;
use crate::domain::apps::requests::{AccessMode, Open};
use crate::domain::files::person_files::FileRecord;
use entity_hash::Hash;
use serde_json::json;

fn row(verb: &str, ext: &[&str], media: &[&str]) -> HandDecl {
    HandDecl { verb: verb.into(), ext: ext.iter().map(|s| s.to_string()).collect(), media: media.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

fn app(key: &str, name: &str, takes_files: bool, opens: Vec<Open>, hands: Vec<HandDecl>, handles: Vec<HandDecl>) -> HandApp {
    HandApp { key: key.into(), name: name.into(), takes_files, opens, hands, handles }
}

fn opens(ext: &[&str], write: bool) -> Open {
    Open { media: None, ext: ext.iter().map(|s| s.to_string()).collect(), mode: if write { AccessMode::Write } else { AccessMode::Read } }
}

/// Their test's `CATALOG`, one app for one.
fn catalog() -> Vec<HandApp> {
    let mut ed_open = row("open", &[], &[]);
    ed_open.args.insert("line".into(), "int".into());
    let mut nix_run = row("run", &["recipe.json"], &["application/x-recipe+json"]);
    nix_run.out = true;
    let mut proj = row("open", &[], &[FOLDER_MEDIA]);
    proj.write = true;
    vec![
        app("ed", "Code Editor", true, vec![opens(&["txt", "json", "md"], true)], vec![row("run", &["*"], &[]), row("open", &["*"], &[])], vec![ed_open]),
        app("nix", "Nix", true, vec![], vec![], vec![nix_run]),
        app("view", "Viewer", true, vec![], vec![], vec![row("open", &["txt"], &[])]),
        app("lone", "Lone", false, vec![], vec![row("open", &["*"], &[])], vec![]),
        app("conv", "Converter", true, vec![], vec![row("run", &["recipe.json"], &[])], vec![]),
        app("insp", "Inspector", true, vec![], vec![row("open", &[], &[FOLDER_MEDIA])], vec![]),
        app("proj", "Projects", true, vec![], vec![], vec![proj]),
    ]
}

fn ids(found: &[(&HandApp, Row)]) -> Vec<String> {
    found.iter().map(|(a, _)| a.key.clone()).collect()
}

// ── (a) no app takes it; a .json is not a recipe ─────────────────────────────

#[test]
fn no_app_takes_it_and_a_plain_json_is_not_a_recipe() {
    let c = catalog();
    assert!(handlers_for(&c, "run", "notes.txt", "").is_empty(), "nothing runs a .txt: no-app");
    // Rule 8b: the plausible wrong spelling — a .json that is not a .recipe.json must not reach a runner.
    assert!(handlers_for(&c, "run", "package.json", "").is_empty(), "a plain .json is not a recipe");
    assert_eq!(ids(&handlers_for(&c, "run", "count.recipe.json", "")), ["nix"], "verb AND type: Code Editor opens .json, it does not run it");
    assert_eq!(ids(&handlers_for(&c, "run", "x.bin", "application/x-recipe+json")), ["nix"], "…or by its media");
}

#[test]
fn an_ending_of_two_parts_is_a_kind_of_its_own() {
    let e = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(ext_match("hello.recipe.json", &e(&["recipe.json"])));
    assert!(ext_match("Hello.Recipe.JSON", &e(&["recipe.json"])), "case is not a kind");
    assert!(ext_match("recipe.json", &e(&["recipe.json"])), "a file named just recipe.json is one");
    assert!(!ext_match("json", &e(&["json"])), "a file named json is not a .json");
    assert!(!ext_match("package.json", &e(&["recipe.json"])));
    assert!(media_match("text/plain; charset=utf-8", &e(&["text/plain"])));
    assert!(media_match("audio/ogg", &e(&["audio/*"])));
    assert!(!media_match("", &e(&["audio/*"])));
}

// ── manifest gates: one list, and the most specific ending first ────────────

#[test]
fn an_open_row_naming_no_type_takes_the_apps_x_opens_and_writes_if_one_edits() {
    let c = catalog();
    let ed = c.iter().find(|a| a.key == "ed").unwrap();
    let r = &ed.rows()[0];
    assert_eq!((r.ext.clone(), r.mode, r.args.get("line").map(String::as_str)), (vec!["txt".to_string(), "json".into(), "md".into()], Mode::Write, Some("int")));
    assert!(rows_of(&[row("run", &[], &[])], &[opens(&["txt"], false)]).is_empty(), "a row that names no type and is not `open` takes NOTHING (never everything)");
}

#[test]
fn the_longer_ending_wins_over_catalog_order_and_is_the_kind_remembered() {
    // Code Editor (json) listed BEFORE Nix (recipe.json): catalog order and specificity disagree (Rule 10).
    let ce = app("code-editor", "Code Editor", true, vec![opens(&["json"], true)], vec![], vec![row("open", &[], &[])]);
    let nx = app("nix", "Nix", true, vec![], vec![], vec![row("open", &["recipe.json"], &[])]);
    let both = [ce, nx];
    let found = handlers_for(&both, "open", "hello.recipe.json", "");
    assert_eq!(ids(&found), ["nix", "code-editor"]);
    assert_eq!(kind_of(&found, "Hello.Recipe.JSON", ""), ".recipe.json", "a pick for a recipe is not every .json's default");
    assert_eq!(kind_of(&handlers_for(&both, "open", "data.json", ""), "data.json", ""), ".json");
    assert_eq!(ids(&handlers_for(&both, "open", "data.json", "")), ["code-editor"], "a plain .json is Code Editor's alone");
    assert_eq!(kind_of(&[], "x.bin", "Application/Octet-Stream; q=1"), "application/octet-stream");
    assert_eq!(kind_of(&[], "x", ""), "?");
    assert_eq!(memory_key("run", ".recipe.json"), "run .recipe.json");
}

// ── (d) a declared arg of the wrong type is refused ─────────────────────────

#[test]
fn a_declared_arg_of_the_wrong_type_is_refused_and_an_undeclared_one_passes() {
    let c = catalog();
    let r = &c[0].rows()[0];
    let a = |v: serde_json::Value| v.as_object().cloned().unwrap();
    assert_eq!(args_fit(r, &a(json!({ "line": "ten" }))), Err("line is int".into()));
    assert_eq!(args_fit(r, &a(json!({ "line": 3 }))), Ok(()));
    assert_eq!(args_fit(r, &a(json!({ "line": 3.5 }))), Err("line is int".into()));
    assert_eq!(args_fit(r, &a(json!({ "why": [1, 2] }))), Ok(()), "an undeclared arg is passed, unread");
}

// ── (g) THE SENDER DECLARES ──────────────────────────────────────────────────

#[test]
fn a_hand_the_sender_did_not_declare_is_refused() {
    let c = catalog();
    let conv = c.iter().find(|a| a.key == "conv").unwrap();
    assert!(!declares(conv, "open", "notes.txt", ""), "undeclared verb");
    assert!(!declares(conv, "run", "package.json", ""), "undeclared kind");
    assert!(declares(conv, "run", "Report.pdf.recipe.json", ""));
    let ed = &c[0];
    assert!(declares(ed, "open", "anything.bin", ""), "`*` is any file");
}

#[test]
fn the_offer_says_who_takes_each_declared_row_never_the_sender() {
    let c = catalog();
    let conv = c.iter().find(|a| a.key == "conv").unwrap();
    assert_eq!(
        takers_of(&c, conv),
        vec![Takers { verb: "run".into(), ext: vec!["recipe.json".into()], media: vec![], to: Some(vec!["Nix".into()]) }]
    );
    let ed = &c[0];
    assert_eq!(takers_of(&c, ed).iter().map(|t| t.to.clone()).collect::<Vec<_>>(), vec![None, None], "an any-file row's takers depend on the file");
    // with no runner installed the row's takers are EMPTY, so the app can say so before the press
    let lonely: Vec<HandApp> = c.iter().filter(|a| a.key != "nix").cloned().collect();
    assert_eq!(takers_of(&lonely, conv)[0].to, Some(vec![]));
    let insp = c.iter().find(|a| a.key == "insp").unwrap();
    assert_eq!(takers_of(&c, insp)[0].to, Some(vec!["Projects".to_string()]), "a folder's takers, by media");
}

#[test]
fn the_map_is_derived_from_both_halves_and_any_file_never_reaches_a_folder_only_receiver() {
    let c = catalog();
    let g = graph(&c);
    let from = |k: &str| g.iter().filter(|e| e.from == k).map(|e| format!("{} {} → {}", e.verb, e.kind, e.to)).collect::<Vec<_>>();
    assert_eq!(from("conv"), ["run .recipe.json → nix"]);
    assert_eq!(from("lone"), ["open * → ed", "open * → view"]);
    assert_eq!(g.iter().filter(|e| e.to == "proj").map(|e| (e.from.as_str(), e.kind.as_str())).collect::<Vec<_>>(), [("insp", FOLDER_MEDIA)]);
}

// ── (k) a folder handed on ───────────────────────────────────────────────────

#[test]
fn a_folder_is_offered_to_the_app_that_takes_folders_alone() {
    let c = catalog();
    let found = handlers_for(&c, "open", "tmux-3.8", FOLDER_MEDIA);
    assert_eq!(ids(&found), ["proj"], "not to the file editors");
    assert_eq!(found[0].1.mode, Mode::Write);
}

// ── (f) `with` ───────────────────────────────────────────────────────────────

fn inline(name: &str, text: &str) -> RawItem {
    RawItem { object: true, name: Some(name.into()), text: Some(text.into()), ..Default::default() }
}

#[test]
fn an_item_is_a_held_file_or_an_inline_copy_within_the_cap() {
    assert_eq!(check_item(&RawItem { object: true, at: Some("h1:/a.txt".into()), ..Default::default() }), Ok(Item::At("h1:/a.txt".into())));
    assert_eq!(
        check_item(&inline("a/b.txt", "hi")),
        Ok(Item::Inline { name: "a_b.txt".into(), media: String::new(), text: true, size: 2 }),
        "an inline name is made safe"
    );
    assert_eq!(check_item(&RawItem { object: true, name: Some("x".into()), ..Default::default() }), Err(why::BAD_REQUEST), "no text, no bytes");
    assert_eq!(check_item(&RawItem { object: false, at: Some("h1:/a".into()), ..Default::default() }), Err(why::BAD_REQUEST), "not an object");
    assert_eq!(check_item(&inline("big.txt", &"x".repeat(ITEM_MAX + 1))), Err(why::TOO_LARGE));
    assert_eq!(
        check_item(&RawItem { object: true, name: Some("b.bin".into()), bytes_len: Some(ITEM_MAX), ..Default::default() }),
        Ok(Item::Inline { name: "b.bin".into(), media: String::new(), text: false, size: ITEM_MAX })
    );
}

#[test]
fn with_names_are_names_never_paths_and_the_caps_hold() {
    let path = [("src/x.c".to_string(), inline("x.c", "x"))];
    assert_eq!(check_with(Some(&path), true).unwrap_err().reason, why::BAD_REQUEST, "a name is a name, never a path");
    let many: Vec<(String, RawItem)> = (0..=WITH_MAX).map(|i| (format!("f{i}"), inline("f", "x"))).collect();
    assert_eq!(check_with(Some(&many), true).unwrap_err().reason, why::TOO_LARGE);
    let heavy: Vec<(String, RawItem)> = ["a", "b", "c", "d"].iter().map(|k| (k.to_string(), inline(k, &"x".repeat(ITEM_MAX)))).chain([("e".to_string(), inline("e", "x"))]).collect();
    assert_eq!(check_with(Some(&heavy), true).unwrap_err().reason, why::TOO_LARGE, "more than WITH_BYTES inline together");
    assert_eq!(check_with(None, true), Ok(vec![]));
    assert_eq!(check_with(None, false).unwrap_err().reason, why::BAD_REQUEST, "with is an object");
    let ok = [("hello.c".to_string(), RawItem { object: true, at: Some("h1:/hello.c".into()), ..Default::default() })];
    assert_eq!(check_with(Some(&ok), true), Ok(vec![("hello.c".into(), Item::At("h1:/hello.c".into()))]));
}

#[test]
fn args_are_an_object_within_the_cap_and_a_result_too() {
    assert_eq!(check_args(None), Ok(serde_json::Map::new()));
    assert_eq!(check_args(Some(&json!([1]))).unwrap_err().reason, why::BAD_REQUEST);
    assert_eq!(check_args(Some(&json!({ "s": "x".repeat(ARGS_MAX) }))).unwrap_err().reason, why::TOO_LARGE);
    assert_eq!(check_result(Some(&json!({ "exit_code": 0 }))), Ok(Some(json!({ "exit_code": 0 }))));
    assert_eq!(check_result(Some(&json!("x".repeat(RESULT_MAX)))), Err("too-large"));
}

#[test]
fn a_verb_is_a_short_lowercase_word() {
    for ok in ["open", "run", "inspect", "a-b2"] {
        assert!(valid_verb(ok), "{ok}");
    }
    for bad in ["", "Open", "2run", "run!", &"a".repeat(33)] {
        assert!(!valid_verb(bad), "{bad}");
    }
}

// ── (b)/(c) one record, one answer, the drops, the queue ─────────────────────

fn record() -> HandRecord {
    let item = Item::Inline { name: "count.recipe.json".into(), media: String::new(), text: true, size: 4 };
    let mut r = HandRecord::new("hand-1".into(), "ed", "Code Editor", "s-ed", "id-7", "run", json!({ "why": "test" }), &item, true, true, 10);
    r.to = Some("nix".into());
    r.to_name = Some("Nix".into());
    r
}

#[test]
fn an_answer_for_a_request_never_handed_another_frames_or_a_second_is_dropped() {
    let mut r = record();
    assert_eq!(classify_done(None, "s-nix"), Err(DoneDrop::Unknown), "an id never issued");
    r.to_session = Some("s-nix".into());
    r.state = State::Delivered;
    assert_eq!(classify_done(Some(&r), "s-view"), Err(DoneDrop::NotYours), "another frame's answer");
    assert_eq!(classify_done(Some(&r), "s-nix"), Ok(()));
    assert!(r.end(State::Done, "receiver", None, None, Some(json!({ "exit_code": 0 })), 20));
    assert_eq!(classify_done(Some(&r), "s-nix"), Err(DoneDrop::AlreadyEnded), "a second answer");
    assert!(!r.end(State::Done, "receiver", None, None, Some(json!({ "exit_code": 1 })), 21), "the first end wins");
    assert_eq!(r.result, Some(json!({ "exit_code": 0 })));
    let mut c = Counts::default();
    for d in [DoneDrop::NotYours, DoneDrop::Unknown, DoneDrop::AlreadyEnded] {
        c.drop(d.as_str());
    }
    assert_eq!(c.dropped_total(), 3);
}

#[test]
fn one_answer_once_and_its_shape() {
    let mut r = record();
    r.state = State::Delivered;
    r.end(State::Done, "receiver", None, None, Some(json!({ "exit_code": 0 })), 20);
    let a = r.done_answer(Some(&json!({ "taken": [] })));
    assert_eq!(a, json!({ "ok": true, "to": "Nix", "result": { "exit_code": 0 }, "taken": [] }));
    assert!(r.set_answer(a.clone()));
    assert!(!r.set_answer(json!({ "ok": false })), "EXACTLY ONE x-hand-result per request");
    assert_eq!(r.answer, Some(a));
    let mut f = record();
    f.end(State::Closed, "closed", Some(why::CLOSED), Some("Nix was closed before it answered".into()), None, 30);
    assert_eq!(f.done_answer(None)["reason"], json!("closed"));
    assert_eq!(HandRecord::refused(why::NO_APP, "no app here takes it", None), json!({ "ok": false, "reason": "no-app", "detail": "no app here takes it" }));
}

#[test]
fn the_record_round_trips_and_the_payload_goes_with_the_end() {
    let mut r = record();
    r.with = vec![WithRec { as_name: "hello.c".into(), name: "hello.c".into(), kind: "file".into() }];
    r.payload = Some(json!({ "verb": "run", "args": { "why": "test" }, "from": { "name": "Code Editor", "link": false }, "item": { "name": "count.recipe.json", "kind": "inline" } }));
    r.item_bytes = Some(vec![1, 2, 3]);
    r.with_bytes.insert("n.bin".into(), vec![9]);
    r.out = Some(OutFolder { folder: "f1".into(), path: "Recipes/count — output".into(), name: "count — output".into(), handle: "h7".into() });
    r.state = State::Opening;
    let back = HandRecord::from_entity(&r.to_entity().unwrap()).unwrap();
    assert_eq!(back, r);
    assert_eq!(back.request_payload()["request"], json!("hand-1"), "the receiver is told which request to answer");
    // `from` is the HOST's word, kept on the record: the sender's own claim never reaches it.
    assert_eq!((back.from.as_str(), back.from_name.as_str()), ("ed", "Code Editor"));
    let mut ended = back.clone();
    ended.end(State::Cancelled, "person", Some(why::CANCELLED), None, None, 40);
    assert_eq!((ended.payload.clone(), ended.item_bytes.clone(), ended.with_bytes.len()), (None, None, 0), "what a receiver was handed is not kept");
    assert!(HandRecord::from_entity(&Entity::new("app/other", vec![0xa0]).unwrap()).is_err(), "type first");
}

#[test]
fn take_is_only_for_a_sender_that_waits_for_the_answer() {
    let item = Item::Inline { name: "q.recipe.json".into(), media: String::new(), text: true, size: 1 };
    let r = HandRecord::new("hand-2".into(), "ed", "Code Editor", "s", "1", "run", json!({}), &item, false, true, 0);
    assert!(!r.take, "a sender that did not ask for the result takes nothing");
    assert!(takes([TAKE_MAX]));
    assert!(!takes([TAKE_MAX, 1]), "past the cap the folder stays (kept: too-large)");
}

#[test]
fn a_request_for_an_app_not_yet_listening_is_held_then_posted_in_order() {
    let mut q = Inbox::default();
    assert_eq!(q.arrive("hand-1"), None, "held — an event before a listener would be lost");
    assert_eq!(q.arrive("hand-2"), None);
    assert_eq!(q.listen(), ["hand-1", "hand-2"], "what waited crosses on listen, in order");
    assert_eq!(q.arrive("hand-3"), Some("hand-3"), "from then on it goes as it comes");
    assert!(q.listening());
}

#[test]
fn a_request_no_new_receiver_took_in_time_is_an_answer() {
    let mut r = record();
    r.state = State::Opening;
    r.delivered = Some(1_000);
    assert!(!r.stale(1_000 + OPENING_DEADLINE_MS));
    assert!(r.stale(1_001 + OPENING_DEADLINE_MS));
    r.state = State::Delivered;
    assert!(!r.stale(u64::MAX), "a taken request is never stale");
}

#[test]
fn old_ended_records_are_pruned_oldest_first_and_open_ones_never() {
    let recs: Vec<(String, u64, bool)> = vec![("a".into(), 3, true), ("b".into(), 1, true), ("c".into(), 0, false), ("d".into(), 2, true)];
    assert_eq!(prune(&recs, 1), ["b", "d"]);
    assert!(prune(&recs, 3).is_empty());
}

// ── the chooser: the operator's target rule ─────────────────────────────────

#[test]
fn the_remembered_app_comes_first_and_an_open_listening_window_before_open_new() {
    let found = vec![("view".to_string(), "Viewer".to_string()), ("ed".to_string(), "Code Editor".to_string())];
    let live = vec![Live { session: "s9".into(), app_key: "ed".into(), window: 4 }];
    let c = choices(&found, Some("ed"), &live);
    let shape: Vec<(String, Option<String>, bool)> = c.iter().map(|x| (x.key.clone(), x.session.clone(), x.remembered)).collect();
    assert_eq!(
        shape,
        vec![("ed".into(), Some("s9".into()), true), ("ed".into(), None, true), ("view".into(), None, false)],
        "the remembered app first, its open window first, then Open new; the default is the first"
    );
    assert_eq!(choices(&found, None, &[])[0].key, "view", "nothing remembered: the most specific first");
    assert_eq!(choices(&found, Some("gone"), &[]).len(), 2, "a remembered app that no longer takes it is not invented");
}

// ── the host's word for a file the sender holds ─────────────────────────────

#[derive(Default)]
struct Mem(std::cell::RefCell<BTreeMap<String, Entity>>);

impl FsTree for Mem {
    fn get(&self, path: &str) -> Option<Entity> {
        self.0.borrow().get(path).cloned()
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        self.0.borrow().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
    }
    fn content_get(&self, _hash: &entity_hash::Hash) -> Option<Entity> {
        None
    }
    fn put_detached(&self, path: String, entity: Entity) {
        self.0.borrow_mut().insert(path, entity);
    }
    fn remove_detached(&self, path: String) {
        self.0.borrow_mut().remove(&path);
    }
    fn remove_over(&self, path: String, _expected: Hash) -> app_fs::CreateFuture {
        let had = self.0.borrow_mut().remove(&path).is_some();
        Box::pin(std::future::ready(Ok(had)))
    }
    fn create(&self, path: String, entity: Entity) -> app_fs::CreateFuture {
        let free = !self.0.borrow().contains_key(&path);
        if free {
            self.0.borrow_mut().insert(path, entity);
        }
        Box::pin(std::future::ready(Ok(free)))
    }
}

const ME: &str = "2KaME";
const FOLDER: &str = "0123456789abcdef0123456789abcdef";

fn rec(bytes: &[u8]) -> FileRecord {
    FileRecord { content: Hash::compute("test", bytes), size: Some(bytes.len() as u64), executable: false, media_type: None, modified_at: Some(7) }
}

fn tree() -> Mem {
    use crate::domain::files::person_files::file_path;
    let m = Mem::default();
    for rel in ["Recipes/hello.recipe.json", "Recipes/hello.c", "Recipes/hello — output/old.txt"] {
        // Pre-A14 records: this fixture's blobs are not real, and a legacy record
        // carries the size these rows read.
        m.put_detached(file_path(ME, FOLDER, rel), crate::domain::files::person_files::legacy_record_entity(&rec(rel.as_bytes())));
    }
    let grant = |h: &str, root: &str, kind: Kind| Grant { handle: h.into(), folder: FOLDER.into(), root: root.into(), kind, mode: Mode::Write, granted_at: 1 };
    m.put_detached(app_fs::grant_path(ME, "ed-1", "h1"), grant("h1", "Recipes", Kind::Folder).to_entity().unwrap());
    m
}

#[test]
fn a_held_file_is_named_and_typed_by_the_hosts_own_record() {
    let t = tree();
    let d = describe(&t, ME, "ed-1", "h1:/hello.recipe.json", false).unwrap();
    assert_eq!((d.name.as_str(), d.kind, d.path.as_str(), d.size), ("hello.recipe.json", Kind::File, "Recipes/hello.recipe.json", 25));
    assert_eq!(describe(&t, ME, "nix-1", "h1:/hello.c", false), Err(Reason::NotGranted), "another app's handle");
    assert_eq!(describe(&t, ME, "ed-1", "h9:/secret.c", false), Err(Reason::NotGranted), "a handle it does not hold");
    assert_eq!(describe(&t, ME, "ed-1", "h1:/", false), Err(Reason::IsFolder), "what goes WITH a hand stays files");
    let f = describe(&t, ME, "ed-1", "h1", true).unwrap();
    assert_eq!((f.kind, f.media.as_str(), f.name.as_str()), (Kind::Folder, FOLDER_MEDIA, "Recipes"), "the item may be a folder");
    assert_eq!(describe(&t, ME, "ed-1", "h1:/../x", true), Err(Reason::BadPath));
}

#[test]
fn the_receiver_gets_its_own_grant_and_the_same_handle_again() {
    let t = tree();
    let d = describe(&t, ME, "ed-1", "h1:/hello.c", false).unwrap();
    let (path, g) = receiver_grant(&t, ME, "nix-1", &d, Mode::Read, 5);
    assert!(path.starts_with(&app_fs::grants_prefix(ME, "nix-1")), "filed under the RECEIVER");
    assert_eq!((g.root.as_str(), g.kind, g.mode), ("Recipes/hello.c", Kind::File, Mode::Read));
    t.put_detached(path.clone(), g.to_entity().unwrap());
    let (again, g2) = receiver_grant(&t, ME, "nix-1", &d, Mode::Read, 6);
    assert_eq!((again, g2.handle.clone()), (path, g.handle.clone()), "handed the same file again: the same handle");
    let item = granted_item(&g, &d);
    assert_eq!((item["kind"].clone(), item["mode"].clone(), item["name"].clone()), (json!("file"), json!("read"), json!("hello.c")));
}

#[test]
fn an_output_folder_is_new_and_never_one_already_there() {
    let t = tree();
    let snap = app_fs::folder_snapshot(&t, ME, FOLDER).unwrap();
    assert_eq!(out_stem("hello.recipe.json"), "hello");
    assert_eq!(out_stem("Report.pdf"), "Report");
    assert_eq!(out_stem(".env"), ".env");
    assert_eq!(out_stem(""), "item");
    assert_eq!(free_out_path(&snap, "Recipes", "hello — output").as_deref(), Some("Recipes/hello — output 2"), "the existing one is never reused");
    assert_eq!(free_out_path(&snap, "", "x — output").as_deref(), Some("x — output"));
    let files = out_files(&t, ME, FOLDER, "Recipes/hello — output");
    assert_eq!(files.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["old.txt"]);
    assert!(out_files(&t, ME, FOLDER, "Recipes/none").is_empty());
}

// ── the declarations survive the release ───────────────────────────────────

#[test]
fn declarations_are_read_off_the_manifest_and_survive_the_release() {
    let (rows, dropped) = decls_from_json(Some(&json!([
        { "verb": "run", "ext": ["recipe.json"], "media": "application/x-recipe+json", "out": true },
        { "verb": "open", "args": { "line": "int" }, "mode": "write" },
        { "verb": "Bad" },
        "nope",
    ])));
    assert_eq!(dropped, 2);
    assert_eq!(rows[0].media, ["application/x-recipe+json"], "a single media string is a list of one");
    assert!(rows[0].out && rows[1].write && !rows[0].write);
    assert_eq!(decode_decls(&encode_decls(&rows)), rows);
    assert_eq!(decls_from_json(None), (vec![], 0));
}

#[test]
fn the_remembered_choices_round_trip() {
    let map = BTreeMap::from([("run .recipe.json".to_string(), "nix-1".to_string())]);
    assert_eq!(remembered_from_entity(&remembered_entity(&map).unwrap()), map);
    assert!(remembered_path(ME).starts_with(&format!("/{ME}/")));
    assert!(record_path(ME, "hand-1").starts_with(&records_prefix(ME)));
    assert!(mint_request().starts_with("hand-"));
}

#[test]
fn an_unreadable_row_on_a_release_is_dropped_and_reported_never_narrowed() {
    let rows = Value::Array(vec![Value::Map(vec![(text("verb"), text("open"))]), Value::Map(vec![(text("verb"), text("Bad"))])]);
    let r = crate::domain::apps::requests::AppRequests::decode(&Value::Map(vec![(text(HANDLES_KEY), rows)]));
    assert_eq!(r.handles.len(), 1, "the readable row is kept");
    assert_eq!(
        r.dropped.iter().map(|d| (d.kind, d.named.clone())).collect::<Vec<_>>(),
        [(crate::domain::apps::requests::RequestKind::Hand, Some(HANDLES_KEY.to_string()))]
    );
    assert!(r.unknown.is_empty(), "the hand's keys are known: {:?}", r.unknown);
}
