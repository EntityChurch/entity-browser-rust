//! `app_hand` — **one app hands an item to the app the person picks**, host
//! side, pure half (`B-250`).
//!
//! The contract is entity-apps' (read-only sibling): `docs/EMBEDDING.md` §8
//! *hand*, `docs/plans/handoff/README.md` §7 (what a host carries), their
//! reference broker `templates/host-hand.js` (`Entity.HostHand`) and its gates
//! `test/hand.test.js`. This module ports the broker's ROUTING, MATCHING,
//! VALIDATION, QUEUE and ONE-ANSWER bookkeeping as functions over plain values,
//! and `dom::app_hand` turns messages, the chooser and the tree into calls on
//! them. Every rule here is gated natively (`make test`).
//!
//! ## What is ours and what is theirs
//!
//! The wire (`x-hand`, `x-hand-result`, `x-hand-request`, `x-hand-listen`,
//! `x-hand-done`, `init['x-hand']`) and the declarations (`x-handles`,
//! `x-hands`) are theirs, and a host never reads the item or the result: it
//! routes on `{ verb, type }` and passes the rest along. What differs from
//! their launcher, and why:
//!
//! - **The record is an ENTITY** (their README §7 item 6), one per request,
//!   at [`record_path`] — and it is also the CHANNEL between two windows: the
//!   sender's player writes it, the receiver's player watches it, and the
//!   answer travels back the same way. Two windows never share Rust state.
//! - **The target is the person's** (operator, 2026-12-01 (g)): the chooser
//!   lists the receiving apps, and for one already running in an open window
//!   that listens it offers THAT window and *Open new* ([`choices`]). Their
//!   launcher has two panes and always used the open one.
//! - **A receiver that cannot take files is not offered a file** ([`handlers_for`]
//!   is theirs; the filter is ours, at the call site): their broker lists it and
//!   then refuses at the grant (`unavailable`), a press that does nothing (`AP83`).
//!
//! ⚠ **The declarations live on the RELEASE** (`x-hands` / `x-handles` under
//! the release's `requests`, read off the source manifest at mint, beside
//! `x-opens`). A deployed catalog entry carries neither, so an app reached that
//! way neither gives nor takes.

use std::collections::BTreeMap;

use entity_ecf::{integer, text, to_ecf, Value};
use entity_entity::Entity;
use serde_json::{json, Map as JsonMap, Value as Json};

use crate::domain::apps::app_fs::{self, FsTree, Grant, Kind, Mode, Reason};
use crate::domain::apps::requests::{AccessMode, Open};

// ---------------------------------------------------------------------------
// The wire — their `Entity.HostHand.MSG`, one list
// ---------------------------------------------------------------------------

/// The `init` key the offer travels under (an object, never `true`).
pub const INIT_KEY: &str = "x-hand";
/// app → host: hand this on.
pub const MSG_GIVE: &str = "x-hand";
/// host → sender: the one answer.
pub const MSG_RESULT: &str = "x-hand-result";
/// host → receiver: a request, once it listens.
pub const MSG_REQUEST: &str = "x-hand-request";
/// receiver → host: from now on, post requests as they come.
pub const MSG_LISTEN: &str = "x-hand-listen";
/// receiver → host: its answer.
pub const MSG_DONE: &str = "x-hand-done";

/// The source manifest key for what an app TAKES.
pub const HANDLES_KEY: &str = "x-handles";
/// The source manifest key for what an app HANDS ON.
pub const HANDS_KEY: &str = "x-hands";

/// Their caps (`host-hand.js`), so an app tuned against the reference host
/// meets the same edges here.
pub const ITEM_MAX: usize = 262_144;
pub const ARGS_MAX: usize = 16_384;
pub const RESULT_MAX: usize = 65_536;
pub const WITH_MAX: usize = 32;
pub const WITH_BYTES: usize = 1_048_576;
/// `take`: outputs carried back as bytes up to this; past it the folder stays.
pub const TAKE_MAX: u64 = 4 * 1_048_576;
/// A request still waiting for a new receiver to start, after this, is an
/// answer (`unavailable`) — their `open()` rejecting, which ours cannot see.
pub const OPENING_DEADLINE_MS: u64 = 60_000;
/// Ended records kept per profile; older ones are removed when a new one is made.
pub const RECORDS_KEPT: usize = 200;
/// `Entity.Sniff.FOLDER` — a folder's media, the one a row names to take one.
pub const FOLDER_MEDIA: &str = "inode/directory";

/// The closed set of refusal reasons on `x-hand-result` (their EMBEDDING §8;
/// `denied` deliberately does not exist yet).
pub mod why {
    pub const NO_APP: &str = "no-app";
    pub const UNDECLARED: &str = "undeclared";
    pub const BAD_REQUEST: &str = "bad-request";
    pub const TOO_LARGE: &str = "too-large";
    pub const NOT_GRANTED: &str = "not-granted";
    pub const UNAVAILABLE: &str = "unavailable";
    pub const CANCELLED: &str = "cancelled";
    pub const CLOSED: &str = "closed";
    pub const FAILED: &str = "failed";
}

// ---------------------------------------------------------------------------
// Declarations — what a release says it takes (`x-handles`) and hands (`x-hands`)
// ---------------------------------------------------------------------------

/// One declared row, **as authored** (case and a leading `.` are compared at
/// use, never rewritten — `requests::Open`'s rule for a publisher's words).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandDecl {
    pub verb: String,
    pub ext: Vec<String>,
    pub media: Vec<String>,
    /// `{ name: 'int'|'number'|'string'|'bool' }`, as authored.
    pub args: BTreeMap<String, String>,
    pub result: Option<String>,
    /// `mode: 'write'` — anything else (or none) is read.
    pub write: bool,
    pub out: bool,
}

/// `^[a-z][a-z0-9-]{0,31}$` — their `VERB`.
pub fn valid_verb(v: &str) -> bool {
    let b = v.as_bytes();
    !b.is_empty() && b.len() <= 32 && b[0].is_ascii_lowercase() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
fn strings(v: Option<&Json>) -> Vec<String> {
    match v {
        Some(Json::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(Json::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// The rows of a source manifest's `x-handles` or `x-hands`, and how many were
/// dropped (not an object, or no valid verb). Read at mint.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn decls_from_json(v: Option<&Json>) -> (Vec<HandDecl>, usize) {
    let Some(Json::Array(rows)) = v else { return (Vec::new(), 0) };
    let mut out = Vec::new();
    let mut dropped = 0;
    for r in rows {
        let Some(o) = r.as_object() else {
            dropped += 1;
            continue;
        };
        let Some(verb) = o.get("verb").and_then(|v| v.as_str()).filter(|v| valid_verb(v)) else {
            dropped += 1;
            continue;
        };
        let args = o
            .get("args")
            .and_then(|a| a.as_object())
            .map(|a| a.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        out.push(HandDecl {
            verb: verb.to_string(),
            ext: strings(o.get("ext")),
            media: strings(o.get("media")),
            args,
            result: o.get("result").and_then(|v| v.as_str()).map(str::to_string),
            write: o.get("mode").and_then(|v| v.as_str()) == Some("write"),
            out: o.get("out").and_then(|v| v.as_bool()) == Some(true),
        });
    }
    (out, dropped)
}

/// For a release we mint: fixed key order, empty lists and defaults omitted.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn encode_decls(rows: &[HandDecl]) -> Value {
    Value::Array(
        rows.iter()
            .map(|r| {
                let mut f = vec![(text("verb"), text(r.verb.as_str()))];
                if !r.ext.is_empty() {
                    f.push((text("ext"), Value::Array(r.ext.iter().map(|e| text(e.as_str())).collect())));
                }
                if !r.media.is_empty() {
                    f.push((text("media"), Value::Array(r.media.iter().map(|e| text(e.as_str())).collect())));
                }
                if !r.args.is_empty() {
                    f.push((text("args"), Value::Map(r.args.iter().map(|(k, v)| (text(k.as_str()), text(v.as_str()))).collect())));
                }
                if let Some(res) = &r.result {
                    f.push((text("result"), text(res.as_str())));
                }
                if r.write {
                    f.push((text("mode"), text("write")));
                }
                if r.out {
                    f.push((text("out"), Value::Bool(true)));
                }
                Value::Map(f)
            })
            .collect(),
    )
}

/// The release's rows back. A row we cannot read is dropped (a request is
/// *not provided*, never narrowed — `requests`' rule).
pub fn decode_decls(v: &Value) -> Vec<HandDecl> {
    let Some(rows) = v.as_array() else { return Vec::new() };
    rows.iter()
        .filter_map(|r| {
            let m = r.as_map()?;
            let get = |k: &str| m.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v);
            let verb = get("verb")?.as_text().filter(|v| valid_verb(v))?.to_string();
            let list = |k: &str| {
                get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_text().map(str::to_string)).collect()).unwrap_or_default()
            };
            Some(HandDecl {
                verb,
                ext: list("ext"),
                media: list("media"),
                args: get("args")
                    .and_then(|v| v.as_map())
                    .map(|a| a.iter().filter_map(|(k, v)| Some((k.as_text()?.to_string(), v.as_text()?.to_string()))).collect())
                    .unwrap_or_default(),
                result: get("result").and_then(|v| v.as_text()).map(str::to_string),
                write: get("mode").and_then(|v| v.as_text()) == Some("write"),
                out: get("out").and_then(|v| v.as_bool()) == Some(true),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Matching — their `rowsOf`, `handsOf`, `extMatch`, `mediaMatch`, `handlersFor`
// ---------------------------------------------------------------------------

/// A row, normalized: endings and media lowercased, a leading dot gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub verb: String,
    pub ext: Vec<String>,
    pub media: Vec<String>,
    pub args: BTreeMap<String, String>,
    pub result: Option<String>,
    pub mode: Mode,
    pub out: bool,
}

fn norm(list: &[String]) -> Vec<String> {
    list.iter().map(|x| x.to_lowercase().trim_start_matches('.').to_string()).filter(|x| !x.is_empty()).collect()
}

/// One installed app, as the hand sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandApp {
    /// R12's state key — what grants, saves and the remembered choice name.
    pub key: String,
    pub name: String,
    /// Its release asks for the person's files (`folder_pick`, `x-fs`): only
    /// such an app can be handed a file or a folder (it reads through `x-fs`).
    pub takes_files: bool,
    pub opens: Vec<Open>,
    pub hands: Vec<HandDecl>,
    pub handles: Vec<HandDecl>,
}

/// What `app` TAKES, normalized. ⭐ An `open` row naming no type takes the
/// app's own `x-opens` endings — ONE list, never a copy of it — and writes if
/// any of them is `edit`. A row that still names no type takes NOTHING (never
/// everything).
pub fn rows_of(handles: &[HandDecl], opens: &[Open]) -> Vec<Row> {
    let mut out = Vec::new();
    for r in handles {
        if !valid_verb(&r.verb) {
            continue;
        }
        let (mut ext, media) = (norm(&r.ext), norm(&r.media));
        let mut write = r.write;
        if ext.is_empty() && media.is_empty() && r.verb == "open" {
            for o in opens {
                ext.extend(norm(&o.ext));
                if o.mode == AccessMode::Write {
                    write = true;
                }
            }
        }
        if ext.is_empty() && media.is_empty() {
            continue;
        }
        out.push(Row {
            verb: r.verb.clone(),
            ext,
            media,
            args: r.args.clone(),
            result: r.result.clone(),
            mode: if write { Mode::Write } else { Mode::Read },
            out: r.out,
        });
    }
    out
}

/// What `app` HANDS ON, in the receiver's row shape; `ext: ['*']` is any file.
pub fn hands_of(hands: &[HandDecl], opens: &[Open]) -> Vec<Row> {
    const ANY: &str = "_any_";
    let marked: Vec<HandDecl> = hands
        .iter()
        .map(|r| if r.ext.iter().any(|e| e == "*") { HandDecl { ext: vec![ANY.into()], ..r.clone() } } else { r.clone() })
        .collect();
    rows_of(&marked, opens)
        .into_iter()
        .map(|r| if r.ext.iter().any(|e| e == ANY) { Row { ext: vec!["*".into()], ..r } } else { r })
        .collect()
}

impl HandApp {
    pub fn rows(&self) -> Vec<Row> {
        rows_of(&self.handles, &self.opens)
    }
    pub fn hand_rows(&self) -> Vec<Row> {
        hands_of(&self.hands, &self.opens)
    }
    /// Did it declare either half — the condition for an offer at all.
    pub fn declares_any(&self) -> bool {
        !self.hands.is_empty() || !self.handles.is_empty()
    }
}

/// ⭐ `notes.recipe.json` ends with `.recipe.json`; a file named just
/// `recipe.json` is one too (an ending of two parts is a kind of its own); a
/// file named `json` is not a `.json`.
pub fn ext_match(name: &str, ext: &[String]) -> bool {
    let n = name.to_lowercase();
    ext.iter().any(|e| (n.len() > e.len() + 1 && n.ends_with(&format!(".{e}"))) || (e.find('.').is_some_and(|i| i > 0) && n == *e))
}

/// `media` (parameters dropped) is one listed, or under a listed `type/*`.
pub fn media_match(media: &str, want: &[String]) -> bool {
    let m = media.split(';').next().unwrap_or("").trim().to_lowercase();
    !m.is_empty() && want.iter().any(|w| *w == m || (w.ends_with("/*") && m.starts_with(&w[..w.len() - 1])))
}

/// Does `app` declare handing `(verb, name, media)`? A hand outside it is
/// refused `undeclared` — the declaration is enforced where it is read.
pub fn declares(app: &HandApp, verb: &str, name: &str, media: &str) -> bool {
    app.hand_rows()
        .iter()
        .any(|r| r.verb == verb && (r.ext.first().is_some_and(|e| e == "*") || ext_match(name, &r.ext) || media_match(media, &r.media)))
}

/// The apps whose rows take `(verb, name, media)`, with the row — the MOST
/// SPECIFIC ending first (a `.recipe.json` goes to what names `recipe.json`
/// before what names `json`), catalog order within the same; a media match
/// alone ranks after any ending.
pub fn handlers_for<'a>(apps: &'a [HandApp], verb: &str, name: &str, media: &str) -> Vec<(&'a HandApp, Row)> {
    let mut out: Vec<(usize, usize, &HandApp, Row)> = Vec::new();
    for (i, a) in apps.iter().enumerate() {
        if let Some(row) = a.rows().into_iter().find(|r| r.verb == verb && (ext_match(name, &r.ext) || media_match(media, &r.media))) {
            let spec = row.ext.iter().filter(|e| ext_match(name, std::slice::from_ref(*e))).map(|e| e.len()).max().unwrap_or(0);
            out.push((spec, i, a, row));
        }
    }
    out.sort_by(|p, q| q.0.cmp(&p.0).then(p.1.cmp(&q.1)));
    out.into_iter().map(|(_, _, a, r)| (a, r)).collect()
}

/// One row of the offer's `hands`: who here takes what the app declared it
/// hands on. `to: None` for an any-file row (which apps take "any file"
/// depends on the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Takers {
    pub verb: String,
    pub ext: Vec<String>,
    pub media: Vec<String>,
    pub to: Option<Vec<String>>,
}

/// Per declared row of `me`, the installed apps (never `me`) that take it.
pub fn takers_of(apps: &[HandApp], me: &HandApp) -> Vec<Takers> {
    me.hand_rows()
        .into_iter()
        .map(|r| {
            if r.ext.first().is_some_and(|e| e == "*") {
                return Takers { verb: r.verb, ext: vec!["*".into()], media: r.media, to: None };
            }
            let mut seen: Vec<&HandApp> = Vec::new();
            for e in &r.ext {
                for (a, _) in handlers_for(apps, &r.verb, &format!("x.{e}"), "") {
                    if !seen.iter().any(|s| s.key == a.key) {
                        seen.push(a);
                    }
                }
            }
            for m in &r.media {
                for (a, _) in handlers_for(apps, &r.verb, "", m) {
                    if !seen.iter().any(|s| s.key == a.key) {
                        seen.push(a);
                    }
                }
            }
            let to = seen.into_iter().filter(|a| a.key != me.key).map(|a| a.name.clone()).collect();
            Takers { verb: r.verb, ext: r.ext, media: r.media, to: Some(to) }
        })
        .collect()
}

/// One link between two installed apps: a sender's declared row meeting a
/// receiver's row of the same verb and a shared ending or media.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    pub from: String,
    pub verb: String,
    pub kind: String,
    pub to: String,
}

/// ⭐ **The map, derived** — every link between the installed apps, computed
/// from both halves of the declarations and never written by hand. Sorted.
#[cfg(test)]
pub fn graph(apps: &[HandApp]) -> Vec<Edge> {
    let mut out = std::collections::BTreeSet::new();
    for a in apps {
        for r in a.hand_rows() {
            if r.ext.first().is_some_and(|e| e == "*") {
                // ⚠ A folder is not "any file": a receiver whose only kind is a
                // folder takes no file, so an any-file row never reaches it.
                for b in apps {
                    let takes_files = b.rows().iter().any(|q| q.verb == r.verb && (!q.ext.is_empty() || q.media.iter().any(|m| m != FOLDER_MEDIA)));
                    if b.key != a.key && takes_files {
                        out.insert(Edge { from: a.key.clone(), verb: r.verb.clone(), kind: "*".into(), to: b.key.clone() });
                    }
                }
                continue;
            }
            let kinds = r.ext.iter().map(|e| (format!(".{e}"), format!("x.{e}"), String::new())).chain(r.media.iter().map(|m| (m.clone(), String::new(), m.clone())));
            for (kind, name, media) in kinds {
                for (b, _) in handlers_for(apps, &r.verb, &name, &media) {
                    if b.key != a.key {
                        out.insert(Edge { from: a.key.clone(), verb: r.verb.clone(), kind: kind.clone(), to: b.key.clone() });
                    }
                }
            }
        }
    }
    out.into_iter().collect()
}

/// What a remembered choice is keyed on: the verb and the most specific ending
/// the item has that some row names, else its media (`?` for none) — so a
/// choice for a recipe never becomes the default for every `.json`.
pub fn kind_of(found: &[(&HandApp, Row)], name: &str, media: &str) -> String {
    let mut best = String::new();
    for (_, r) in found {
        for e in &r.ext {
            if ext_match(name, std::slice::from_ref(e)) && e.len() > best.len() {
                best = e.clone();
            }
        }
    }
    if !best.is_empty() {
        return format!(".{best}");
    }
    let m = media.split(';').next().unwrap_or("").trim().to_lowercase();
    if m.is_empty() { "?".into() } else { m }
}

/// The remembered choice's key: `{verb} {kind}`.
pub fn memory_key(verb: &str, kind: &str) -> String {
    format!("{verb} {kind}")
}

/// The args a row declares: a declared name of the wrong type is refused
/// (`Err("line is int")`); an undeclared one is passed, unread.
pub fn args_fit(row: &Row, args: &JsonMap<String, Json>) -> Result<(), String> {
    for (k, t) in &row.args {
        let Some(v) = args.get(k) else { continue };
        let fits = match t.as_str() {
            "int" => v.as_i64().is_some() || v.as_u64().is_some() || v.as_f64().is_some_and(|f| f.fract() == 0.0 && f.is_finite()),
            "number" => v.is_number(),
            "string" => v.is_string(),
            "bool" => v.is_boolean(),
            _ => true,
        };
        if !fits {
            return Err(format!("{k} is {t}"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Validation — their `itemIn` and the `with` / `args` checks
// ---------------------------------------------------------------------------

/// One item as it came off the wire, before it is trusted. `bytes_len` is the
/// `ArrayBuffer`'s length, read before a byte is copied into wasm.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawItem {
    pub object: bool,
    pub at: Option<String>,
    pub name: Option<String>,
    pub media: Option<String>,
    pub text: Option<String>,
    pub bytes_len: Option<usize>,
}

/// One item, checked: a file the app holds (`at`), or an inline copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    At(String),
    /// `text` is `false` for bytes. `size` is the text's length in UTF-16
    /// units (the reference's `.length`) or the bytes'.
    Inline { name: String, media: String, text: bool, size: usize },
}

/// A refusal with the reason (the wire code) and a detail for the app's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub reason: &'static str,
    pub detail: String,
}

fn refusal(reason: &'static str, detail: impl Into<String>) -> Refusal {
    Refusal { reason, detail: detail.into() }
}

/// An inline name made safe: separators and control characters become `_`, at
/// most 200 characters.
pub fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).take(200).collect()
}

/// `{at}` (a file the app holds) or `{name, text|bytes, media?}` ≤ [`ITEM_MAX`].
pub fn check_item(raw: &RawItem) -> Result<Item, &'static str> {
    if raw.object {
        if let Some(at) = raw.at.as_ref().filter(|a| !a.is_empty()) {
            return Ok(Item::At(at.clone()));
        }
    }
    let name = raw.name.as_ref().filter(|n| raw.object && !n.is_empty()).ok_or(why::BAD_REQUEST)?;
    let (text, size) = match (&raw.text, raw.bytes_len) {
        (Some(t), _) => (true, t.encode_utf16().count()),
        (None, Some(n)) => (false, n),
        (None, None) => return Err(why::BAD_REQUEST),
    };
    if size > ITEM_MAX {
        return Err(why::TOO_LARGE);
    }
    Ok(Item::Inline { name: safe_name(name), media: raw.media.clone().unwrap_or_default().chars().take(120).collect(), text, size })
}

/// `^[^/\\\0-\x1f]{1,120}$` — a name in `with` is a name, never a path.
pub fn valid_with_name(k: &str) -> bool {
    let n = k.chars().count();
    (1..=120).contains(&n) && !k.chars().any(|c| c == '/' || c == '\\' || (c as u32) < 0x20)
}

/// `with`: up to [`WITH_MAX`] named items, ≤ [`WITH_BYTES`] inline together.
/// `None` for an absent `with`; `Err` refuses the whole hand.
pub fn check_with(with: Option<&[(String, RawItem)]>, is_object: bool) -> Result<Vec<(String, Item)>, Refusal> {
    let Some(entries) = with else {
        return if is_object { Ok(Vec::new()) } else { Err(refusal(why::BAD_REQUEST, format!("with is at most {WITH_MAX} named items"))) };
    };
    if !is_object {
        return Err(refusal(why::BAD_REQUEST, format!("with is at most {WITH_MAX} named items")));
    }
    if entries.len() > WITH_MAX {
        return Err(refusal(why::TOO_LARGE, format!("with is at most {WITH_MAX} named items")));
    }
    let mut out = Vec::new();
    let mut bytes = 0usize;
    for (k, raw) in entries {
        let item = if valid_with_name(k) { check_item(raw) } else { Err(why::BAD_REQUEST) };
        let item = item.map_err(|r| refusal(r, format!("with \u{201c}{}\u{201d} is not an item", k.chars().take(60).collect::<String>())))?; // i18n-ignore — a refusal detail for the app's log
        if let Item::Inline { size, .. } = &item {
            bytes += size;
        }
        out.push((k.clone(), item));
    }
    if bytes > WITH_BYTES {
        return Err(refusal(why::TOO_LARGE, format!("what goes with it is at most {WITH_BYTES} bytes inline")));
    }
    Ok(out)
}

/// `args`: an object (absent = `{}`), at most [`ARGS_MAX`] as JSON.
pub fn check_args(args: Option<&Json>) -> Result<JsonMap<String, Json>, Refusal> {
    match args {
        None | Some(Json::Null) => Ok(JsonMap::new()),
        Some(Json::Object(m)) => {
            if serde_json::to_string(m).map(|s| s.len()).unwrap_or(usize::MAX) > ARGS_MAX {
                Err(refusal(why::TOO_LARGE, "args are too large"))
            } else {
                Ok(m.clone())
            }
        }
        Some(_) => Err(refusal(why::BAD_REQUEST, "args is an object")),
    }
}

/// A receiver's `result`, as it may cross: ≤ [`RESULT_MAX`] as JSON. `Err` is
/// the drop's reason (counted, never delivered).
pub fn check_result(result: Option<&Json>) -> Result<Option<Json>, &'static str> {
    match result {
        None => Ok(None),
        Some(v) => match serde_json::to_string(v) {
            Ok(s) if s.len() <= RESULT_MAX => Ok(Some(v.clone())),
            Ok(_) => Err("too-large"),
            Err(_) => Err("bad-result"),
        },
    }
}

// ---------------------------------------------------------------------------
// The host's word for a file the sender holds — never the sender's
// ---------------------------------------------------------------------------

/// What a sender's `at` is, from the HOST's records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    /// The person's folder (`files/{folder}/`) and the path inside it.
    pub folder: String,
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub media: String,
    pub size: u64,
    pub version: Option<String>,
}

/// ⭐ **A file (or, `folder_ok`, a folder) the app `app_key` holds at `at`** —
/// read through ITS OWN grant, named and typed from the host's records. A
/// handle the app does not hold is `not-granted`; a folder where only a file
/// may go is `is-folder` (what goes WITH a hand stays files).
pub fn describe(t: &dyn FsTree, me: &str, app_key: &str, at: &str, folder_ok: bool) -> Result<Described, Reason> {
    let (handle, rel) = app_fs::parse_address(at)?;
    let grant = t
        .get(&app_fs::grant_path(me, app_key, &handle))
        .and_then(|e| Grant::from_entity(&e).ok())
        .filter(|g| g.handle == handle)
        .ok_or(Reason::NotGranted)?;
    let path = grant.resolve(&rel)?;
    let prefix = crate::domain::files::person_files::folder_prefix(me, &grant.folder);
    let entries: Vec<(String, Entity)> = t
        .list(&prefix)
        .into_iter()
        .filter_map(|p| Some((p.strip_prefix(&prefix)?.to_string(), t.get(&p)?)))
        .collect();
    if entries.is_empty() {
        return Err(Reason::NotFound);
    }
    let (listing, label) = app_fs::listing_from(entries, &|h| t.content_get(h));
    let snap = app_fs::snapshot(&listing);
    let node = snap.get(&path).ok_or(Reason::NotFound)?;
    if node.kind == Kind::Folder && !folder_ok {
        return Err(Reason::IsFolder);
    }
    let name = match path.rsplit_once('/') {
        Some((_, last)) => last.to_string(),
        None if path.is_empty() => label.unwrap_or_else(|| grant.folder.clone()),
        None => path.clone(),
    };
    Ok(Described {
        folder: grant.folder.clone(),
        path,
        name,
        kind: node.kind,
        media: if node.kind == Kind::Folder { FOLDER_MEDIA.into() } else { node.media.clone() },
        size: node.size,
        version: node.version.clone(),
    })
}

/// The receiver's OWN grant on what the sender held (Open with's grant), and
/// where it is filed. `None` mode → the row's.
pub fn receiver_grant(t: &dyn FsTree, me: &str, receiver: &str, d: &Described, mode: Mode, now_ms: u64) -> (String, Grant) {
    let prefix = app_fs::grants_prefix(me, receiver);
    let grants: Vec<Grant> = t.list(&prefix).into_iter().filter_map(|p| t.get(&p)).filter_map(|e| Grant::from_entity(&e).ok()).collect();
    let g = app_fs::grant_for(&grants, &d.folder, &d.path, d.kind, mode, now_ms);
    (app_fs::grant_path(me, receiver, &g.handle), g)
}

/// The item a receiver is handed for a granted file or folder — Open with's.
pub fn granted_item(g: &Grant, d: &Described) -> Json {
    match d.kind {
        Kind::Folder => json!({ "handle": g.handle, "name": d.name, "kind": "folder", "mode": g.mode.as_str(), "media": FOLDER_MEDIA }),
        Kind::File => json!({ "handle": g.handle, "name": d.name, "kind": "file", "mode": g.mode.as_str(), "size": d.size, "version": d.version, "media": d.media }),
    }
}

// ---------------------------------------------------------------------------
// `out` — a NEW folder for what the receiver writes back
// ---------------------------------------------------------------------------

/// The stem an output folder is named from: a `.recipe.json`, then one
/// ending, taken off (`hello.recipe.json` → `hello`); never empty.
pub fn out_stem(name: &str) -> String {
    let lower = name.to_lowercase();
    let s = if lower.ends_with(".recipe.json") { &name[..name.len() - ".recipe.json".len()] } else { name };
    let s = match s.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()) => stem,
        _ => s,
    };
    if s.is_empty() { "item".into() } else { s.to_string() }
}

/// The `n`th name to try for an output folder: `base`, then `base 2`, …
pub fn numbered_dir(base: &str, n: u32) -> String {
    if n <= 1 { base.to_string() } else { format!("{base} {n}") }
}

/// ⭐ **A NEW folder — nothing there is ever replaced**: the first of
/// `dir/base`, `dir/base 2`, … that nothing in `snap` names.
pub fn free_out_path(snap: &app_fs::Snapshot, dir: &str, base: &str) -> Option<String> {
    (1..=999).map(|n| numbered_dir(base, n)).map(|b| if dir.is_empty() { b } else { format!("{dir}/{b}") }).find(|p| !snap.contains_key(p))
}

/// Every FILE under the output folder `rel` in `folder`, with its path inside
/// it and its record.
pub fn out_files(t: &dyn FsTree, me: &str, folder: &str, rel: &str) -> Vec<(String, crate::domain::files::person_files::FileRecord)> {
    use crate::domain::files::person_files::{file_path, read_record, Record};
    let prefix = format!("{}/", file_path(me, folder, rel));
    t.list(&prefix)
        .into_iter()
        .filter_map(|p| {
            let inside = p.strip_prefix(&prefix)?.to_string();
            match read_record(&t.get(&p)?) {
                Ok(Record::File(r)) => Some((inside, r)),
                _ => None,
            }
        })
        .collect()
}

/// `take`: the files go back as bytes when they fit in [`TAKE_MAX`] together.
pub fn takes(sizes: impl IntoIterator<Item = u64>) -> bool {
    // Saturating: a size that could not be read is `u64::MAX` (over the limit).
    sizes.into_iter().fold(0u64, u64::saturating_add) <= TAKE_MAX
}

// ---------------------------------------------------------------------------
// The chooser — the operator's target rule
// ---------------------------------------------------------------------------

/// A live receiving window in this tab: its session and its window number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub session: String,
    pub app_key: String,
    pub window: u64,
}

/// One button in the chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub key: String,
    pub name: String,
    /// `Some`: that open window, which listens. `None`: open a new one.
    pub session: Option<String>,
    pub window: Option<u64>,
    /// The remembered app for this verb and kind.
    pub remembered: bool,
}

/// ⭐ **The chooser's list** (operator, 2026-12-01 (g)): the receiving apps in
/// `found`'s order with the remembered one first; for an app running in an
/// open window that listens, THAT window first, then *Open new*. The first
/// entry is the default.
pub fn choices(found: &[(String, String)], remembered: Option<&str>, live: &[Live]) -> Vec<Choice> {
    let mut apps: Vec<&(String, String)> = found.iter().collect();
    if let Some(i) = remembered.and_then(|r| apps.iter().position(|(k, _)| k == r)) {
        let a = apps.remove(i);
        apps.insert(0, a);
    }
    let mut out = Vec::new();
    for (key, name) in apps {
        let is_remembered = remembered == Some(key.as_str());
        for l in live.iter().filter(|l| &l.app_key == key) {
            out.push(Choice { key: key.clone(), name: name.clone(), session: Some(l.session.clone()), window: Some(l.window), remembered: is_remembered });
        }
        out.push(Choice { key: key.clone(), name: name.clone(), session: None, window: None, remembered: is_remembered });
    }
    out
}

// ---------------------------------------------------------------------------
// The queue — a request waits for `x-hand-listen`
// ---------------------------------------------------------------------------

/// ⚠ **A message to an app that is not listening yet is a lost event.**
/// Between its init and its `receive()` an app has no listener for
/// `x-hand-request`, so the host holds requests until `x-hand-listen` and then
/// posts what waited, in order.
#[derive(Debug, Default)]
pub struct Inbox<T> {
    listening: bool,
    held: Vec<T>,
}

impl<T> Inbox<T> {
    /// A request arrives: `Some` = post it now; `None` = held.
    pub fn arrive(&mut self, req: T) -> Option<T> {
        if self.listening {
            Some(req)
        } else {
            self.held.push(req);
            None
        }
    }
    /// The app said `x-hand-listen`: what waited, in order.
    pub fn listen(&mut self) -> Vec<T> {
        self.listening = true;
        std::mem::take(&mut self.held)
    }
    #[cfg(test)]
    pub fn listening(&self) -> bool {
        self.listening
    }
}

// ---------------------------------------------------------------------------
// ONE RECORD PER REQUEST — kept as an entity, and the channel between windows
// ---------------------------------------------------------------------------

/// `app/entity-browser/hand` — one request, its route and its one answer.
pub const RECORD_TYPE: &str = "app/entity-browser/hand";

/// Where the records live, in THIS profile's tree.
pub fn records_prefix(me: &str) -> String {
    format!("/{me}/app/{}/apps/hand/", crate::app_paths::APP_ID)
}

pub fn record_path(me: &str, request: &str) -> String {
    format!("{}{request}", records_prefix(me))
}

/// The remembered receiver per `{verb} {kind}`.
pub const REMEMBERED_TYPE: &str = "app/entity-browser/hand-with";

pub fn remembered_path(me: &str) -> String {
    crate::app_paths::settings_path(crate::app_paths::APP_ID, me, "hand-with")
}

pub fn remembered_from_entity(entity: &Entity) -> BTreeMap<String, String> {
    if entity.entity_type != REMEMBERED_TYPE {
        return BTreeMap::new();
    }
    let Ok(value) = ciborium::from_reader::<Value, _>(entity.data.as_slice()) else { return BTreeMap::new() };
    value.as_map().map(|m| m.iter().filter_map(|(k, v)| Some((k.as_text()?.to_string(), v.as_text()?.to_string()))).collect()).unwrap_or_default()
}

pub fn remembered_entity(map: &BTreeMap<String, String>) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(map.iter().map(|(k, v)| (text(k.as_str()), text(v.as_str()))).collect()));
    Entity::new(REMEMBERED_TYPE, data).map_err(|e| e.to_string())
}

/// A fresh request id — unique across windows and reloads.
pub fn mint_request() -> String {
    format!("hand-{}", crate::domain::files::person_files::mint_folder_id())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The person is choosing (written only if the sender goes meanwhile).
    Choosing,
    /// Waiting for a NEW receiver's init to take it.
    Opening,
    /// Handed to one receiving window (`to_session`).
    Delivered,
    Done,
    Failed,
    Cancelled,
    Closed,
    NoApp,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Choosing => "choosing",
            State::Opening => "opening",
            State::Delivered => "delivered",
            State::Done => "done",
            State::Failed => "failed",
            State::Cancelled => "cancelled",
            State::Closed => "closed",
            State::NoApp => "no-app",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "choosing" => State::Choosing,
            "opening" => State::Opening,
            "delivered" => State::Delivered,
            "done" => State::Done,
            "failed" => State::Failed,
            "cancelled" => State::Cancelled,
            "closed" => State::Closed,
            "no-app" => State::NoApp,
            _ => return None,
        })
    }
    pub fn ended(self) -> bool {
        !matches!(self, State::Choosing | State::Opening | State::Delivered)
    }
}

/// One item that went WITH the hand, by the host's name for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithRec {
    pub as_name: String,
    pub name: String,
    /// `file` or `inline`.
    pub kind: String,
}

/// The `out` folder the host made: where, and the receiver's write grant on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutFolder {
    pub folder: String,
    pub path: String,
    pub name: String,
    pub handle: String,
}

/// ⭐ **ONE RECORD PER REQUEST** — shaped like their `publicRecord` (the
/// process bridge's), plus what the channel needs: who to hand it to, the
/// payload until it is taken, and the one answer until it is posted.
#[derive(Debug, Clone, PartialEq)]
pub struct HandRecord {
    pub request: String,
    /// The sender's state key and the host's name for it (never the sender's).
    pub from: String,
    pub from_name: String,
    /// The sending frame (a player mount) and the id it asked under.
    pub from_session: String,
    pub sender_id: String,
    pub to: Option<String>,
    pub to_name: Option<String>,
    /// The receiving frame, once one was chosen or took it.
    pub to_session: Option<String>,
    pub verb: String,
    pub args: Json,
    pub item_name: Option<String>,
    /// `file` · `folder` · `inline`.
    pub item_kind: String,
    pub with: Vec<WithRec>,
    pub want_result: bool,
    pub take: bool,
    pub state: State,
    /// `receiver` · `person` · `closed` · `host`.
    pub ended_by: Option<String>,
    pub reason: Option<String>,
    pub detail: Option<String>,
    pub result: Option<Json>,
    pub created: u64,
    pub delivered: Option<u64>,
    pub ended: Option<u64>,
    /// What the receiver is handed (`x-hand-request` without the request id),
    /// inline bytes apart. Cleared once the request ends.
    pub payload: Option<Json>,
    pub item_bytes: Option<Vec<u8>>,
    pub with_bytes: BTreeMap<String, Vec<u8>>,
    pub out: Option<OutFolder>,
    /// The sender's one answer (`x-hand-result` without its id).
    pub answer: Option<Json>,
    /// Posted to the sender. An answer never posted is HELD on the record.
    pub answered: bool,
    /// The sender takes the outputs back as bytes: its own host settles the
    /// folder before it posts.
    pub settle_take: bool,
}

/// Why an `x-hand-done` is DROPPED (counted, never delivered).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoneDrop {
    /// No such request.
    Unknown,
    /// A request this frame was never handed.
    NotYours,
    /// A second answer.
    AlreadyEnded,
}

impl DoneDrop {
    pub fn as_str(self) -> &'static str {
        match self {
            DoneDrop::Unknown => "unknown",
            DoneDrop::NotYours => "not-yours",
            DoneDrop::AlreadyEnded => "already-ended",
        }
    }
}

/// ⚠ **An answer for a request this frame was never handed is dropped** — a
/// frame can name any id it likes; only the record says whose it is.
pub fn classify_done(rec: Option<&HandRecord>, session: &str) -> Result<(), DoneDrop> {
    let r = rec.ok_or(DoneDrop::Unknown)?;
    if r.to_session.as_deref() != Some(session) {
        return Err(DoneDrop::NotYours);
    }
    if r.state.ended() {
        return Err(DoneDrop::AlreadyEnded);
    }
    Ok(())
}

impl HandRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(request: String, from: &str, from_name: &str, from_session: &str, sender_id: &str, verb: &str, args: Json, item: &Item, want_result: bool, take: bool, now: u64) -> Self {
        let (item_name, item_kind) = match item {
            Item::At(_) => (None, "file"),
            Item::Inline { name, .. } => (Some(name.clone()), "inline"),
        };
        HandRecord {
            request,
            from: from.into(),
            from_name: from_name.into(),
            from_session: from_session.into(),
            sender_id: sender_id.into(),
            to: None,
            to_name: None,
            to_session: None,
            verb: verb.into(),
            args,
            item_name,
            item_kind: item_kind.into(),
            with: Vec::new(),
            want_result,
            // The outputs go back as bytes only to a sender that waits for the answer.
            take: take && want_result,
            state: State::Choosing,
            ended_by: None,
            reason: None,
            detail: None,
            result: None,
            created: now,
            delivered: None,
            ended: None,
            payload: None,
            item_bytes: None,
            with_bytes: BTreeMap::new(),
            out: None,
            answer: None,
            answered: false,
            settle_take: false,
        }
    }

    /// End it — `false` when it already ended (the first end wins). The
    /// payload goes with the end: what a receiver was handed is not kept.
    pub fn end(&mut self, state: State, by: &str, reason: Option<&str>, detail: Option<String>, result: Option<Json>, now: u64) -> bool {
        if self.state.ended() {
            return false;
        }
        self.state = state;
        self.ended_by = Some(by.into());
        self.ended = Some(now);
        self.reason = reason.map(str::to_string);
        self.detail = detail.map(|d| d.chars().take(500).collect());
        if result.is_some() {
            self.result = result;
        }
        self.payload = None;
        self.item_bytes = None;
        self.with_bytes.clear();
        true
    }

    /// ⭐ **ONE ANSWER, ONCE** — set only while none is set.
    pub fn set_answer(&mut self, answer: Json) -> bool {
        if self.answer.is_some() {
            return false;
        }
        self.answer = Some(answer);
        true
    }

    /// The refusal the sender hears.
    pub fn refused(reason: &str, detail: &str, to: Option<&str>) -> Json {
        let mut a = json!({ "ok": false, "reason": reason, "detail": detail });
        if let Some(to) = to {
            a["to"] = json!(to);
        }
        a
    }

    /// What a request answered at delivery (no result asked) says.
    pub fn delivered_answer(&self) -> Json {
        json!({ "ok": true, "to": self.to_name })
    }

    /// The answer a receiver's done makes — `out_answer` is what settling the
    /// output folder gave (`{out}` · `{taken}` · `{out, kept}` · nothing).
    pub fn done_answer(&self, out_answer: Option<&Json>) -> Json {
        if self.state == State::Done {
            let mut a = json!({ "ok": true, "to": self.to_name });
            if let Some(r) = &self.result {
                a["result"] = r.clone();
            }
            if let Some(Json::Object(o)) = out_answer {
                for (k, v) in o {
                    a[k] = v.clone();
                }
            }
            a
        } else {
            json!({ "ok": false, "reason": self.reason.clone().unwrap_or_else(|| why::FAILED.into()), "detail": self.detail, "to": self.to_name })
        }
    }

    /// The `x-hand-request` a receiver gets (inline bytes added by the host).
    pub fn request_payload(&self) -> Json {
        let mut p = self.payload.clone().unwrap_or_else(|| json!({}));
        p["request"] = json!(self.request);
        p
    }

    /// ⏳ A request a new receiver never took within the deadline.
    pub fn stale(&self, now: u64) -> bool {
        self.state == State::Opening && now.saturating_sub(self.delivered.unwrap_or(self.created)) > OPENING_DEADLINE_MS
    }

    pub fn to_entity(&self) -> Result<Entity, String> {
        let js = |v: &Json| text(serde_json::to_string(v).unwrap_or_default());
        let opt = |f: &mut Vec<(Value, Value)>, k: &str, v: &Option<String>| {
            if let Some(v) = v {
                f.push((text(k), text(v.as_str())));
            }
        };
        let mut f = vec![
            (text("request"), text(self.request.as_str())),
            (text("from"), text(self.from.as_str())),
            (text("from_name"), text(self.from_name.as_str())),
            (text("from_session"), text(self.from_session.as_str())),
            (text("sender_id"), text(self.sender_id.as_str())),
            (text("verb"), text(self.verb.as_str())),
            (text("args"), js(&self.args)),
            (text("item_kind"), text(self.item_kind.as_str())),
            (text("state"), text(self.state.as_str())),
            (text("want_result"), Value::Bool(self.want_result)),
            (text("take"), Value::Bool(self.take)),
            (text("created"), integer(self.created as i64)),
            (text("answered"), Value::Bool(self.answered)),
            (text("settle_take"), Value::Bool(self.settle_take)),
        ];
        opt(&mut f, "to", &self.to);
        opt(&mut f, "to_name", &self.to_name);
        opt(&mut f, "to_session", &self.to_session);
        opt(&mut f, "item_name", &self.item_name);
        opt(&mut f, "ended_by", &self.ended_by);
        opt(&mut f, "reason", &self.reason);
        opt(&mut f, "detail", &self.detail);
        if !self.with.is_empty() {
            f.push((
                text("with"),
                Value::Array(
                    self.with
                        .iter()
                        .map(|w| Value::Map(vec![(text("as"), text(w.as_name.as_str())), (text("name"), text(w.name.as_str())), (text("kind"), text(w.kind.as_str()))]))
                        .collect(),
                ),
            ));
        }
        if let Some(r) = &self.result {
            f.push((text("result"), js(r)));
        }
        if let Some(t) = self.delivered {
            f.push((text("delivered"), integer(t as i64)));
        }
        if let Some(t) = self.ended {
            f.push((text("ended"), integer(t as i64)));
        }
        if let Some(p) = &self.payload {
            f.push((text("payload"), js(p)));
        }
        if let Some(b) = &self.item_bytes {
            f.push((text("item_bytes"), Value::Bytes(b.clone())));
        }
        if !self.with_bytes.is_empty() {
            f.push((text("with_bytes"), Value::Map(self.with_bytes.iter().map(|(k, v)| (text(k.as_str()), Value::Bytes(v.clone()))).collect())));
        }
        if let Some(o) = &self.out {
            f.push((
                text("out"),
                Value::Map(vec![
                    (text("folder"), text(o.folder.as_str())),
                    (text("path"), text(o.path.as_str())),
                    (text("name"), text(o.name.as_str())),
                    (text("handle"), text(o.handle.as_str())),
                ]),
            ));
        }
        if let Some(a) = &self.answer {
            f.push((text("answer"), js(a)));
        }
        Entity::new(RECORD_TYPE, to_ecf(&Value::Map(f))).map_err(|e| e.to_string())
    }

    /// Type first, the routing fields required: a half record routes nothing.
    pub fn from_entity(entity: &Entity) -> Result<Self, String> {
        if entity.entity_type != RECORD_TYPE {
            return Err(format!("not a {RECORD_TYPE}: {}", entity.entity_type));
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("cbor: {e}"))?;
        let map = value.as_map().ok_or("record is not a map")?;
        let get = |k: &str| map.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v);
        let txt = |k: &str| get(k).and_then(|v| v.as_text()).map(str::to_string);
        let need = |k: &str| txt(k).ok_or(format!("record has no {k}"));
        let num = |k: &str| get(k).and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i128::from(i)).ok());
        let flag = |k: &str| get(k).and_then(|v| v.as_bool()) == Some(true);
        let json_of = |k: &str| txt(k).and_then(|s| serde_json::from_str::<Json>(&s).ok());
        let bytes = |v: &Value| match v {
            Value::Bytes(b) => Some(b.clone()),
            _ => None,
        };
        Ok(HandRecord {
            request: need("request")?,
            from: need("from")?,
            from_name: need("from_name")?,
            from_session: need("from_session")?,
            sender_id: need("sender_id")?,
            to: txt("to"),
            to_name: txt("to_name"),
            to_session: txt("to_session"),
            verb: need("verb")?,
            args: json_of("args").unwrap_or_else(|| json!({})),
            item_name: txt("item_name"),
            item_kind: need("item_kind")?,
            with: get("with")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|w| {
                            let m = w.as_map()?;
                            let g = |k: &str| m.iter().find(|(key, _)| key.as_text() == Some(k)).and_then(|(_, v)| v.as_text()).map(str::to_string);
                            Some(WithRec { as_name: g("as")?, name: g("name")?, kind: g("kind")? })
                        })
                        .collect()
                })
                .unwrap_or_default(),
            want_result: flag("want_result"),
            take: flag("take"),
            state: State::parse(&need("state")?).ok_or("record state")?,
            ended_by: txt("ended_by"),
            reason: txt("reason"),
            detail: txt("detail"),
            result: json_of("result"),
            created: num("created").unwrap_or(0),
            delivered: num("delivered"),
            ended: num("ended"),
            payload: json_of("payload"),
            item_bytes: get("item_bytes").and_then(bytes),
            with_bytes: get("with_bytes")
                .and_then(|v| v.as_map())
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.as_text()?.to_string(), bytes(v)?))).collect())
                .unwrap_or_default(),
            out: get("out").and_then(|v| v.as_map()).and_then(|m| {
                let g = |k: &str| m.iter().find(|(key, _)| key.as_text() == Some(k)).and_then(|(_, v)| v.as_text()).map(str::to_string);
                Some(OutFolder { folder: g("folder")?, path: g("path")?, name: g("name")?, handle: g("handle")? })
            }),
            answer: json_of("answer"),
            answered: flag("answered"),
            settle_take: flag("settle_take"),
        })
    }
}

/// Which ended records to remove so at most `keep` remain, oldest first:
/// `(path, created, ended)`.
pub fn prune(records: &[(String, u64, bool)], keep: usize) -> Vec<String> {
    let mut ended: Vec<&(String, u64, bool)> = records.iter().filter(|r| r.2).collect();
    if ended.len() <= keep {
        return Vec::new();
    }
    ended.sort_by_key(|r| r.1);
    let n = ended.len() - keep;
    ended.into_iter().take(n).map(|r| r.0.clone()).collect()
}

// ---------------------------------------------------------------------------
// Every end and every drop, counted (their `counts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub given: u32,
    pub refused: BTreeMap<String, u32>,
    pub dropped: BTreeMap<String, u32>,
}

impl Counts {
    pub fn refuse(&mut self, why: &str) {
        *self.refused.entry(why.into()).or_insert(0) += 1;
    }
    pub fn drop(&mut self, why: &str) {
        *self.dropped.entry(why.into()).or_insert(0) += 1;
    }
    pub fn dropped_total(&self) -> u32 {
        self.dropped.values().sum()
    }
}

#[cfg(test)]
mod tests;
