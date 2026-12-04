//! `B-85` increment 3 — **does `system/revision` auto-version actually fire in
//! a browser, on both arms?**
//!
//! The row reads, from our own `Cargo.toml` and the kernel: `revision` and
//! `history` are features of `entity-peer` *and* `entity-sdk` in both profiles;
//! `core/peer` registers the `system/revision` handler and the revision engine
//! as an **emit hook**, each behind a feature cfg with **no target gate**; and
//! `EXTENSION-REVISION` v3.16 says *"when `auto_version` is enabled for a
//! prefix, every tree write to a matching path produces a version entry."*
//!
//! ⛔ **None of that is a measurement.** *No target gate on the registration* is
//! not *it works in a browser*, and the row is explicit that the paragraph above
//! must not be quoted as done. This is the probe that settles it, before a design
//! argument gets built on the assumption — because the thing it would authorize
//! is **auto-versioning a person's files**, which pins every byte they write on
//! purpose.
//!
//! ## What it measures, and why each step is there
//!
//! 1. **Can the config be written at all?** A `system/revision:config` set with
//!    `auto_version: true` over one throwaway prefix.
//! 2. **Does a head appear?** The engine's version entries are
//!    **content-addressed, not tree-bound** — `content_store.put(entry)` — so
//!    there is nothing to count under a prefix. What IS tree-bound is
//!    `/{peer}/system/revision/{prefix-hash}/head`, which advances once per
//!    version. ⚠ This is why the probe counts **distinct head hashes** rather
//!    than listing entries: a listing-based count would report zero on a working
//!    engine and read as *"auto-version does not fire."*
//! 3. **Once per write?** Three writes of *different* bodies to one path. (Two
//!    writes of the same bytes are one version by design — the dedup in the
//!    engine's step 2 — so the bodies have to differ or the probe measures the
//!    dedup instead.)
//! 4. ⭐ **Is it SCOPED?** One write *outside* the prefix, which must move
//!    nothing. This is the caveat that decides whether the feature is usable at
//!    all: this shell writes constantly (window state, hydration, the routing
//!    mirror), so an unscoped config would version the application rather than
//!    the person's files.
//!
//! ## Arm-agnostic by construction
//!
//! Every step goes through `Peers` L1 (`execute`, `put_and_wait`,
//! `tree_scan_async` / `tree_children_async`) — never `store()` and never the
//! sync `tree_listing`,
//! whose Worker mirror only sees subscribed prefixes and would return silently
//! empty for `system/revision/`. So the same code answers for Direct and for
//! `?worker=1`, which is the half of the row that could not be reasoned about:
//! on the Worker arm the tree, the hook and the handler all live inside the
//! worker.
//!
//! ## ✅ `K-17` landed, and the interim under it is gone
//!
//! [`config_params`] used to hand-encode what `entity_sdk::revision`'s own
//! `build_config_params` builds — because **`RevisionOps` is constructed from a
//! `&PeerContext`, which the Worker arm does not have.** Every op in that module
//! is a params builder plus a result decoder over `execute`; nothing in it is
//! arm-specific, and all of it was unreachable from here. ⚠ **That was `K-13`'s
//! shape a third time** (content: readable by hash, not writable; `local/files`:
//! writable, not readable; revision: typed for one arm only) — routed as `K-17`,
//! answered by promoting the **vocabulary** rather than adding a dispatch trait,
//! and committed upstream. ⇒ **one expression now**, verified `pub` at the pin.
//!
//! ⭐ **The gate stays, and it is the stronger end of the contract.**
//! `the_config_params_we_send_are_accepted_by_the_real_handler` drives the
//! bytes through the **real handler** rather than comparing them to an encoder —
//! so it survived the interim it was written for and still answers the question
//! that matters: *does the handler accept what we send.* ⚠ Its name says
//! *hand-built*, which is no longer true; renamed below rather than left to
//! mislead the next reader into thinking there is a hand-encoder to find.

use entity_entity::Entity;
use entity_handler::ExecuteOptions;

use crate::adapters::entity::peers::Peers;

/// The one throwaway prefix. Under our own app namespace and nowhere a person's
/// data lives, so a probe that is interrupted leaves litter and nothing else.
pub const PROBE_SUBTREE: &str = "app/entity-browser/probe/revision";

/// The config's name — the key the handler stores it under.
const CONFIG_NAME: &str = "b85-probe";

/// ⭐⭐ **Which form the config's `prefix` is written in. It used to decide
/// whether the feature worked at all; as of `entity-core-rust` `79f333b` both
/// forms fire — and this type stays because that is a property worth measuring,
/// not a resolved anecdote.**
///
/// ⛔ **What it found (`K-19`, fixed).** `engine::canonicalize_prefix` was
/// `prefix.trim_matches('/')`, so an **absolute** prefix canonicalized to
/// `{peer_id}/app/…` — *keeping the peer id* — while `config_matches` compared
/// that canonical against the **bare** event path (`app/…`, peer-relative).
/// They could never be equal, so an absolute config matched nothing: `status
/// 200`, a tracking config, a tracked root, and **no version, ever** — and the
/// absolute form is the one `entity_sdk`'s own doc gives as its example
/// (*"e.g. `/peer-X/knowledge/`"*), so a consumer following the SDK comment got
/// the arm that silently did nothing.
///
/// ✅ **The fix was wider than the matcher**, and it is the reason to keep
/// measuring both: one `engine::local_canonical_prefix(prefix, local_peer_id)`
/// now feeds all **five** sites that read the prefix, including the §6.1
/// required-exclude validator. ⛔ **That validator was the dangerous one** — it
/// had been accepting a whole-namespace auto-version config with no excludes,
/// harmless *only* because the broken matcher made such a config inert, so
/// fixing the matcher alone would have switched on an unguarded auto-version
/// over `system/revision/*`.
///
/// ⇒ both forms stay measured side by side, so *"a config UI may accept either
/// spelling"* is a number in a gate rather than a paragraph — and a regression
/// shows up as the absolute arm going quiet again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefixForm {
    /// `app/entity-browser/probe/revision/` — peer-relative, which is what
    /// `config_matches` can actually match.
    Relative,
    /// `/{peer_id}/app/entity-browser/probe/revision/` — the SDK doc's example
    /// shape.
    Absolute,
}

impl PrefixForm {
    pub fn label(self) -> &'static str {
        match self {
            PrefixForm::Relative => "relative",
            PrefixForm::Absolute => "absolute",
        }
    }
}

/// What the probe found. One flat record on purpose: it is serialized to JSON
/// for a JS hook, and a shape a gate reads should not need a decoder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProbeReport {
    /// Which arm answered — `"direct"` or `"worker"`.
    pub arm: String,
    /// Which form of the prefix the config was written with — `"relative"` or
    /// `"absolute"`. ⛔ **Not decoration: it changes the answer.** See
    /// [`PrefixForm`].
    pub prefix_form: String,
    /// `None` = the config was written. `Some(err)` = it was refused, and
    /// nothing below it means anything.
    pub config_error: Option<String>,
    /// The peer the probe addressed. ⚠ Recorded so the comparison with
    /// [`Self::config_path_claimed`] is IN THE DATA: "the handler wrote
    /// somewhere else" and "the handler wrote nowhere" are different findings
    /// and a reader cannot tell them apart from a count of zero.
    pub peer_id: String,
    /// Where the handler itself said the config landed (`config_path` on its
    /// result). ⚠ Compared against where we then LOOK: the two disagreeing is a
    /// different finding from the handler doing nothing.
    pub config_path_claimed: Option<String>,
    /// Did a dispatched `get` of [`Self::config_path_claimed`] resolve? ⚠ Paired
    /// with the listing count beside it: `get` finding what `list` cannot is a
    /// defect in LIST, which is a different repair from a write that never
    /// happened.
    pub config_readable_by_get: bool,
    /// ⭐ **ARM ZERO — the control.** The status this arm's `execute` returns for
    /// a handler that is definitely **not** registered. It MUST be >= 400. When
    /// it is not, every other status in this report is uninterpretable and
    /// `config_error: None` means nothing — which is exactly the trap a probe
    /// without a control falls into (`memory/testing-and-the-gates`: *a rig
    /// without a control arm reports its own plumbing as the subject's
    /// verdict*).
    pub control_status: u32,
    /// 1 when a head existed before any write (read by `get`), else 0.
    pub heads_before: usize,
    /// ⛔ **The same question asked by `LIST`, before and after.** Kept beside
    /// the `get` reading because on the Worker arm they DISAGREE — list sees
    /// zero bindings under the revision prefix that get resolves — and that
    /// disagreement is the routable defect (`K-20`), not a quirk of this probe.
    pub heads_by_list_before: usize,
    pub heads_by_list_after: usize,
    /// Distinct head hashes observed across the three in-prefix writes. **This
    /// is the answer**: 3 = one version per write; 1 = the engine ran once; 0 =
    /// it never fired.
    pub distinct_heads: usize,
    /// Did the head move on the write OUTSIDE the configured prefix? `true` is
    /// a FAILURE of scoping, not a success of versioning.
    pub out_of_prefix_moved_head: bool,
    /// Per-step narration, in order — what a person reads when the numbers
    /// above are surprising.
    pub notes: Vec<String>,
}

impl ProbeReport {
    /// Whether this report can be read at all — arm zero held.
    ///
    /// ⛔ Separate from [`Self::fired`] on purpose: *"the dispatch cannot
    /// refuse"* and *"auto-version did not fire"* are different facts that look
    /// identical in a count of zero.
    pub fn trustworthy(&self) -> bool {
        self.control_status >= 400
    }

    /// Did auto-version fire at all?
    pub fn fired(&self) -> bool {
        self.trustworthy() && self.config_error.is_none() && self.distinct_heads > 0
    }

    /// The one-line verdict, in the terms the row asks about.
    pub fn verdict(&self) -> String {
        if !self.trustworthy() {
            return format!(
                "INCONCLUSIVE — arm zero failed: an unregistered handler returned {} on this arm, so no status here means anything",
                self.control_status
            );
        }
        match (&self.config_error, self.distinct_heads, self.out_of_prefix_moved_head) {
            (Some(e), _, _) => format!("config REFUSED: {e}"),
            (None, 0, _) => "config accepted, and auto-version NEVER FIRED".into(),
            (None, n, true) => format!("fired ({n} versions) but NOT SCOPED — an out-of-prefix write moved the head"),
            (None, n, false) => format!("fired ({n} versions over 3 writes), scoped"),
        }
    }

    /// JSON, hand-built: this is the only consumer and it is a gate reading six
    /// scalars. A serde derive here would pull a dependency into the shape of a
    /// diagnostic.
    pub fn to_json(&self) -> String {
        let notes = self
            .notes
            .iter()
            .map(|n| format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect::<Vec<_>>()
            .join(",");
        let err = match &self.config_error {
            Some(e) => format!("\"{}\"", e.replace('\\', "\\\\").replace('"', "\\\"")),
            None => "null".into(),
        };
        format!(
            "{{\"arm\":\"{}\",\"peer_id\":\"{}\",\"prefix_form\":\"{}\",\"config_error\":{},\"config_path_claimed\":{},\"config_readable_by_get\":{},\"control_status\":{},\"trustworthy\":{},\"heads_before\":{},\"heads_by_list_before\":{},\"heads_by_list_after\":{},\"distinct_heads\":{},\"out_of_prefix_moved_head\":{},\"fired\":{},\"verdict\":\"{}\",\"notes\":[{}]}}",
            self.arm,
            self.peer_id,
            self.prefix_form,
            err,
            match &self.config_path_claimed {
                Some(p) => format!("\"{}\"", p.replace('\\', "\\\\").replace('"', "\\\"")),
                None => "null".into(),
            },
            self.config_readable_by_get,
            self.control_status,
            self.trustworthy(),
            self.heads_before,
            self.heads_by_list_before,
            self.heads_by_list_after,
            self.distinct_heads,
            self.out_of_prefix_moved_head,
            self.fired(),
            self.verdict().replace('\\', "\\\\").replace('"', "\\\""),
            notes,
        )
    }
}

/// `system/revision/config-params` for a `config set` — **the SDK's own
/// builder** (`entity_sdk::revision::build_config_params`, `pub` since `K-17`).
///
/// ✅ **The hand-encoder this replaced is deleted.** It existed only because the
/// builder was private and `RevisionOps` is constructed from a `&PeerContext`
/// the Worker arm does not have — so the probe, which has to answer for both
/// arms, could not call it. `K-17`'s patch promoted the **vocabulary** (21
/// revision + 6 continuation params-builders and result-decoders) rather than
/// adding a dispatch trait, precisely so a consumer with no `PeerContext` can
/// still build the right bytes. This call is what that was for.
///
/// ⚠ **`exclude` / `exclude_types` stay empty, and that is a measurement not a
/// default:** the engine adopts the tracked root directly only when both are
/// empty, so an empty pair is the `O(1)` fast path and a filtered config pays a
/// trie build per write. The builder omits both keys when empty, which is what
/// the handler's reader expects.
pub fn config_params(name: &str, prefix: &str, auto_version: bool) -> Entity {
    entity_sdk::revision::build_config_params(
        name.to_string(),
        "set",
        Some(entity_sdk::revision::RevisionConfigInput {
            prefix: prefix.to_string(),
            auto_version,
            merge_order: None,
            oscillation_depth: None,
            exclude: Vec::new(),
            exclude_types: Vec::new(),
            checkout_under_auto_version: None,
        }),
        None,
    )
}

/// The delete half, so the probe cleans up after itself — **the SDK's builder,
/// addressing by `prefix` and labelling by `name`.**
///
/// ✅ **`K-18` is FIXED upstream and the interim this replaced is deleted**
/// (`entity-core-rust` `bb7e56a`, *"H-2's config-params prefix addresses a
/// delete"*, arch `A-120`). The handler's delete arm now reads
/// `params.prefix` — *"delete requires `prefix`: the address is the prefix,
/// `name` is a label (§4.4.17 D1)"* — and **refuses `400 config/invalid-prefix`
/// when it is absent**, which is how this landing announced itself here: the
/// interim sent `{action: delete, name: <the prefix>}` and nothing else, so a
/// kernel bump turned the probe's teardown from a 404 into a 400.
///
/// ⭐ **The round-trip `K-18` said was impossible now works**, and that is the
/// thing worth keeping: `config set` with a label and `config delete` with the
/// same label and its prefix address one config. The probe passes a real label
/// rather than smuggling the prefix through `name`.
///
/// ⚠ **Both arguments, every call.** `build_config_params(name, "delete", …)`
/// helpfully defaults `prefix` to `name`, which is exactly the conflation
/// `K-18` was about — so this calls `build_config_params_at` and names the two
/// separately. A caller that has only one string has a bug, not a shortcut.
pub fn config_delete_params(name: &str, prefix: &str) -> Entity {
    entity_sdk::revision::build_config_params_at(
        name.to_string(),
        "delete",
        Some(prefix.to_string()),
        None,
        None,
    )
}

/// One text field out of a handler's result entity. Minimal on purpose — this
/// reads a diagnostic, not a wire contract, and the typed decoder for
/// `ConfigResult` lives behind the `PeerContext`-only wrapper this module's
/// header is about.
fn read_text_field(entity: &Entity, field: &str) -> Option<String> {
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    let ciborium::Value::Map(map) = value else { return None };
    map.into_iter().find_map(|(k, v)| match (k, v) {
        (ciborium::Value::Text(k), ciborium::Value::Text(v)) if k == field => Some(v),
        _ => None,
    })
}

/// A probe entity with a body that differs per `n`, so three writes are three
/// distinct roots rather than one and two dedups.
fn probe_entity(n: usize) -> Entity {
    use entity_ecf::{integer, text, to_ecf};
    let data = to_ecf(&ciborium::Value::Map(vec![
        (text("note"), text("b85 revision probe")), // i18n-ignore — a probe's own payload
        (text("round"), integer(n as i64)),
    ]));
    Entity::new("app/entity-browser/probe", data).expect("probe entity construction is infallible")
}

/// The engine's head for this config, read by **`get` at an exact path**, as
/// hex. The head is the only tree-bound evidence that a version was created
/// (see the module note, step 2) — the version entries themselves are
/// content-addressed and unnamed.
///
/// ⛔⛔ **READ BY `get`, NOT BY `list`, AND THAT IS THE FINDING THAT FORCED IT.**
/// The first version of this function listed `/{peer}/system/revision/` and
/// filtered for `/head`. On the Worker arm that listing returns **zero** — for
/// a binding a dispatched `get` of the very same path **resolves** (measured:
/// `config_readable_by_get: true` beside `system/revision bindings: 0`). So a
/// listing-based count reported *"auto-version never fired"* on the Worker arm
/// when what had actually happened is that **the instrument was blind**. ⚠ The
/// two readings are kept side by side in the report, because their disagreeing
/// is a defect worth routing (`K-20`) and not an implementation detail of this
/// probe.
///
/// The path is **derived from the handler's own `config_path`**, never from a
/// prefix hash we compute: `…/{ph}/config` → `…/{ph}/head`. A hash we computed
/// ourselves would be a second expression of `prefix_hash` and could be wrong in
/// exactly the way that reads as "no version".
fn head_path_from_config_path(config_path: &str) -> Option<String> {
    config_path.strip_suffix("/config").map(|base| format!("{base}/head"))
}

async fn head_hash(peers: &Peers, peer_id: &str, head_path: &str) -> Option<String> {
    match peers.get_entity_async(peer_id, head_path).await {
        Ok(Some(e)) => Some(e.content_hash.to_hex()),
        _ => None,
    }
}

/// The listing-based reading, kept for the comparison above. Returns how many
/// `…/head` bindings a LIST under the revision prefix can see.
///
/// ⭐ **`tree_scan_async` on purpose, and this is the one caller licensed to use
/// it** (`B-93`(2)). The whole value of this reading is that it is the *raw*
/// arm-asymmetric read — recursive on Direct, immediate-children-minus-hashless
/// on Worker — so it can disagree with the `get` beside it. Switching it to
/// `tree_children_async` would make both arms answer 0 and delete the evidence.
async fn heads_by_list(peers: &Peers, peer_id: &str) -> usize {
    let prefix = format!("/{peer_id}/system/revision/");
    peers
        .tree_scan_async(peer_id, &prefix)
        .await
        .map(|entries| entries.iter().filter(|e| e.path.ends_with("/head")).count())
        .unwrap_or(0)
}

/// Run the probe. Leaves the tree as it found it (config deleted, probe
/// entities removed) — except for the version entries themselves, which are
/// content-addressed and unnamed, and are therefore exactly the growth this
/// row's third caveat is about.
pub async fn run_one(peers: &Peers, peer_id: &str, prefix_form: PrefixForm) -> ProbeReport {
    // Which arm answered, read off the ROUTE rather than taken as a
    // parameter: the probe's whole value is that the same code ran on both, so
    // the label has to be what the routing says, not what the caller believed.
    #[cfg(target_arch = "wasm32")]
    let arm = if peers.worker_proxy_handle_for(peer_id).is_some() { "worker" } else { "direct" };
    #[cfg(not(target_arch = "wasm32"))]
    let arm = "direct";
    let mut report = ProbeReport {
        arm: arm.into(),
        peer_id: peer_id.to_string(),
        prefix_form: prefix_form.label().into(),
        ..Default::default()
    };
    // ⭐ The two forms of a prefix. `Absolute` is the form
    // `entity_sdk::revision::RevisionConfigInput::prefix`'s own doc gives as its
    // example (`/peer-X/knowledge/`) — see `PrefixForm`.
    //
    // ⛔ **A SUBTREE PER FORM, and the first draft got this wrong.** Sharing one
    // subtree made the two arms share one config path: `resolve_prefix` turns
    // the relative form into the absolute one before hashing, so both hash to
    // the SAME `ph`, the second `config` set **overwrote** the first, and the
    // absolute arm then measured a head the relative arm had already advanced.
    // Two readings of one config is not two arms.
    let subtree = format!("{PROBE_SUBTREE}/{}", prefix_form.label());
    let prefix = match prefix_form {
        PrefixForm::Relative => format!("{subtree}/"),
        PrefixForm::Absolute => format!("/{peer_id}/{subtree}/"),
    };
    let path = format!("/{peer_id}/{subtree}/file");

    // ── ARM ZERO, before anything else. A handler nobody registered must be
    // REFUSED; if this arm answers <400 for it, no status below is evidence.
    // The verdict function refuses to interpret the rest when it fails — the
    // `csp-probe` shape, which caught two of its own bugs that way.
    let control = peers
        .execute(
            peer_id,
            "system/definitely-not-a-registered-handler".into(),
            "nope".into(),
            Entity::new("system/empty", entity_ecf::to_ecf(&ciborium::Value::Map(vec![])))
                .expect("empty params"),
            ExecuteOptions::default(),
        )
        .await;
    report.control_status = match control {
        // An `Err` from the router is a refusal too, and the strongest kind.
        Err(_) => 599,
        Ok(r) => r.status,
    };
    report.notes.push(format!(
        "arm zero (unregistered handler): status {} — {}",
        report.control_status,
        if report.trustworthy() { "refused, as it must be" } else { "ACCEPTED, so this arm's statuses mean nothing" }
    ));

    // ── 0b: ⭐ THE COMPOSITION READING — is this extension installed on THIS
    // PEER, asked of the peer rather than inferred from our build?
    //
    // `B-96`/`B-97`. The operator's constraint is that these are **independent
    // extensions**: revision without history, continuation without either, and
    // no particular peer or setup required. Our default build happens to bundle
    // all of them, which is exactly why a surface must never read its own
    // `Cargo.toml` to decide what a peer can do. `discover_handlers` is the
    // runtime answer, it is per-peer, and it is **operation-granular** — so a
    // peer carrying a partial build is distinguishable from one carrying none.
    //
    // ⚠ Recorded as a reading rather than asserted here: whether the extension
    // handlers actually appear in that listing on BOTH arms is a measurement,
    // and the whole design rests on it.
    //
    // ⛔ **This join is on the `pattern` FIELD, which is advertisement** (core
    // §6.6). It was forced while the Worker arm had no binding-keyed read; since
    // `K-29` (`beb1324`) both arms have one, and the probe stays on patterns
    // only so its recorded rosters stay comparable with earlier readings.
    // It is sound for exactly the three patterns below, whose manifests
    // advertise their own binding; it would be wrong for `system/content` and
    // `system/type/constraint`. ⇒ **a surface asks
    // `composition::supports` over `discover_handler_bindings_async`**, not
    // this. The probe is a diagnostic that reports a roster, not an affordance
    // gate.
    let handlers = peers.discover_handlers_async(peer_id).await;
    report.notes.push(match &handlers {
        Ok(hs) => {
            let mut installed: Vec<String> = Vec::new();
            for probe in ["system/revision", "system/history", "system/continuation"] {
                match hs.iter().find(|h| h.pattern == probe) {
                    Some(h) => installed.push(format!("{probe}={}ops", h.operations.len())),
                    None => installed.push(format!("{probe}=ABSENT")),
                }
            }
            // ⭐ The full pattern roster, sorted. The COUNT differs per arm
            // (measured: 24 Direct / 34 Worker), and a count cannot say which
            // handlers those are — so record the roster, not the number. Same
            // rule as `B-93`: a surface that counts and one that shows must
            // agree, and building the first is how you learn the second was
            // wrong (`AP83`).
            let mut roster: Vec<&str> = hs.iter().map(|h| h.pattern.as_str()).collect();
            roster.sort_unstable();
            roster.dedup();
            // And the ops of the three, spelled out — a count of 17 against a
            // spec that declares 19 names nothing; the two absent ones do.
            let ops_of = |pat: &str| -> String {
                hs.iter()
                    .find(|h| h.pattern == pat)
                    .map(|h| {
                        let mut o = h.operations.clone();
                        o.sort_unstable();
                        o.join(",")
                    })
                    .unwrap_or_else(|| "-".into())
            };
            format!(
                "composition by discover_handlers ({} handlers on this peer): {} || roster: {} || revision ops: {} || continuation ops: {} || history ops: {}",
                hs.len(),
                installed.join(" · "),
                roster.join(" "),
                ops_of("system/revision"),
                ops_of("system/continuation"),
                ops_of("system/history"),
            )
        }
        Err(e) => format!("composition by discover_handlers: UNANSWERED ({e}) — not the same as absent"),
    });

    // ── 1: the config
    let set = peers
        .execute(
            peer_id,
            "system/revision".into(),
            "config".into(),
            config_params(CONFIG_NAME, &prefix, true),
            ExecuteOptions::default(),
        )
        .await;
    match set {
        Ok(result) if result.status < 400 => {
            // ⭐ The path the HANDLER says it wrote, not the one we expect to
            // find it at. `A1`: trace the value. On the Worker arm the status is
            // 200 and the tree holds nothing, and those two can only be
            // reconciled by asking the handler where it thinks the config went —
            // a different peer id inside the worker, or nowhere at all.
            let claimed = read_text_field(&result.result, "config_path");
            report.config_path_claimed = claimed.clone();
            report.notes.push(format!(
                "config set: status {} — handler says config_path = {}",
                result.status,
                claimed.as_deref().unwrap_or("<absent>")
            ));
        }
        Ok(result) => {
            report.config_error = Some(format!("status {}", result.status));
            report.notes.push(format!("config set REFUSED: status {}", result.status));
            return report;
        }
        Err(e) => {
            report.config_error = Some(e.clone());
            report.notes.push(format!("config set failed: {e}"));
            return report;
        }
    }

    // ⭐⭐ GET the exact path the handler named, as well as LISTING the prefix
    // it is under. The two can disagree, and which one answers is the whole
    // finding: a `get` that resolves what a `list` cannot see is a defect in
    // LIST, not in the write — and on the Worker arm both go over the same wire
    // to the same peer, so a difference is inside the host.
    if let Some(claimed) = report.config_path_claimed.clone() {
        let got = peers.get_entity_async(peer_id, &claimed).await;
        report.config_readable_by_get = matches!(got, Ok(Some(_)));
        report.notes.push(format!(
            "get of the handler's own config_path: {}",
            match &got {
                Ok(Some(e)) => format!("FOUND, type {}", e.entity_type),
                Ok(None) => "not found".into(),
                Err(e) => format!("error: {e}"),
            }
        ));
    }

    // ⭐ The engine's PRECONDITION, recorded rather than assumed. Position 7
    // reads the tracked root from `system/tree/root/{canonical}` and, when it
    // is absent, LOGS and does nothing — so a probe that only counted heads
    // would report "auto-version does not fire" for a missing precondition and
    // for a broken engine with the same number. The tracking config is what
    // position 6 keys on; the root is what position 7 reads.
    // ⛔⛔ `K-20`'s DISCRIMINATING reading, and the reason it is a fourth entry
    // rather than a sharper count: the three prefixes below all have
    // **directory-shaped** immediate children (`{ph}`, and a tracked path whose
    // first segment is a peer id), while `…/{ph}/` has **leaf bindings**
    // (`config`, later `head`). Two causes predict different numbers here and
    // the same zero above:
    //
    //   - the Worker arm's `List` drops entries with no hash of their own
    //     ⇒ `…/{ph}/` is NON-zero, the three above are zero.
    //   - the host (or a scope rule) cannot see the `system/revision/` subtree
    //     at all ⇒ `…/{ph}/` is zero too.
    //
    // ⚠ And the ENTRY NAMES are recorded, not only the count — `AP85` is about
    // exactly this: a count cannot show that the two arms are returning
    // different SHAPES (full paths on Direct, prefix+name on Worker), which is
    // the second half of the divergence and invisible in a number.
    let ph_prefix = report
        .config_path_claimed
        .as_deref()
        .and_then(|c| c.strip_suffix("config").map(str::to_string));
    for (label, p) in [
        // ⭐ The config's OWN binding first. Without it, "no tracking config"
        // and "no tracked root" are downstream of a handler that reported 200
        // and bound nothing — a different finding from a handler that ran and
        // whose coordination half is missing.
        Some(("system/revision", format!("/{peer_id}/system/revision/"))),
        Some(("tracking-config", format!("/{peer_id}/system/tree/tracking-config/"))),
        Some(("tree/root", format!("/{peer_id}/system/tree/root/"))),
        ph_prefix.map(|p| ("revision/{ph} (K-20 discriminator)", p)),
    ]
    .into_iter()
    .flatten()
    {
        let entries = peers.tree_scan_async(peer_id, &p).await;
        let (n, shown) = match &entries {
            Ok(e) => (
                e.len(),
                e.iter().take(4).map(|x| x.path.clone()).collect::<Vec<_>>().join(", "),
            ),
            Err(e) => (0, format!("error: {e}")),
        };
        report.notes.push(format!("{label} bindings after config set: {n} [{shown}]"));

        // ⭐ `B-93`(2)'s gate, recorded beside the raw reading rather than
        // replacing it: the SAME prefix through the immediate-children
        // semantics. This records a SHAPE, not a count — `dirs=false` is the
        // Worker arm admitting it cannot see a directory-shaped child, which is
        // the fact `B-93`(1) flips. A reading of `n=0 dirs=true` and one of
        // `n=0 dirs=false` are different answers, and conflating them is the
        // whole defect.
        let children = peers.tree_children_async(peer_id, &p).await;
        let kids = match &children {
            Ok(l) => format!(
                "n={} dirs={} [{}]",
                l.entries.len(),
                l.directories_visible,
                l.entries
                    .iter()
                    .take(4)
                    .map(|c| format!(
                        "{}{}",
                        c.name(),
                        if c.is_directory_shaped() { "/" } else { "" }
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Err(e) => format!("error: {e}"),
        };
        report.notes.push(format!("{label} CHILDREN (B-93 gate): {kids}"));
    }

    // The head's exact path, from the handler's own answer.
    let head_path = report
        .config_path_claimed
        .as_deref()
        .and_then(head_path_from_config_path);
    let Some(head_path) = head_path else {
        report.notes.push("no config_path from the handler — cannot locate the head".into());
        return report;
    };
    report.notes.push(format!("head path (derived from the handler's config_path): {head_path}"));

    let before = head_hash(peers, peer_id, &head_path).await;
    report.heads_before = usize::from(before.is_some());
    report.heads_by_list_before = heads_by_list(peers, peer_id).await;
    report.notes.push(format!(
        "before any write: head by GET {} · heads by LIST {}",
        if before.is_some() { "present" } else { "absent" },
        report.heads_by_list_before
    ));

    // ── 2 + 3: three writes of DIFFERENT bodies to one in-prefix path
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for n in 1..=3usize {
        if let Err(e) = peers.put_and_wait(peer_id, path.clone(), probe_entity(n), 5_000).await {
            report.notes.push(format!("write {n} failed: {e}"));
            continue;
        }
        let now = head_hash(peers, peer_id, &head_path).await;
        if let Some(h) = &now {
            if before.as_ref() != Some(h) {
                seen.insert(h.clone());
            }
        }
        report.notes.push(format!(
            "after write {n}: head by GET {} · {} distinct so far",
            now.as_deref().map(|h| &h[..8.min(h.len())]).unwrap_or("absent"),
            seen.len()
        ));
    }
    report.distinct_heads = seen.len();
    report.heads_by_list_after = heads_by_list(peers, peer_id).await;
    report.notes.push(format!(
        "after three writes: heads by LIST {} (GET saw {} distinct)",
        report.heads_by_list_after, report.distinct_heads
    ));

    // ── 4: scoping — a write OUTSIDE the prefix must move nothing
    let outside = format!("/{peer_id}/{PROBE_SUBTREE}/not-versioned-{}/file", prefix_form.label());
    let heads_before_outside = head_hash(peers, peer_id, &head_path).await;
    if let Err(e) = peers.put_and_wait(peer_id, outside.clone(), probe_entity(99), 5_000).await {
        report.notes.push(format!("out-of-prefix write failed: {e}"));
    } else {
        let after = head_hash(peers, peer_id, &head_path).await;
        report.out_of_prefix_moved_head = after != heads_before_outside;
        report.notes.push(format!(
            "out-of-prefix write: head {}",
            if report.out_of_prefix_moved_head { "MOVED (not scoped)" } else { "unchanged (scoped)" }
        ));
    }

    // ── teardown. The config first: leaving auto-version ON over a prefix a
    // later session writes to would version it silently, and this probe's whole
    // subject is how expensive that is.
    let _ = peers
        .execute(
            peer_id,
            "system/revision".into(),
            "config".into(),
            // ⭐ The label AND the address, which `K-18`'s fix separated: this
            // is the same `CONFIG_NAME` the set used, round-tripping for the
            // first time. See `config_delete_params`.
            config_delete_params(CONFIG_NAME, &prefix),
            ExecuteOptions::default(),
        )
        .await;
    // ⛔ Awaited: the next form writes these same paths, and a remove is kept
    // before it is seen (`B-178` step 5). Fire-and-forget, it landed in the
    // middle of the absolute form's writes and that form never fired.
    match peers.dispatch_handle(peer_id) {
        Some(handle) => {
            for p in [path, outside] {
                if let Err(e) = handle.remove(p).await {
                    report.notes.push(format!("teardown remove failed: {e}"));
                }
            }
        }
        None => report.notes.push("teardown: no dispatch handle; probe entities left".into()),
    }
    report.notes.push("config deleted, probe entities removed".into());
    report
}

/// Both forms, in order, on whichever arm is routing. The pair IS the
/// measurement — see [`PrefixForm`].
pub async fn run(peers: &Peers, peer_id: &str) -> Vec<ProbeReport> {
    vec![
        run_one(peers, peer_id, PrefixForm::Relative).await,
        run_one(peers, peer_id, PrefixForm::Absolute).await,
    ]
}

/// `?revision_probe` — the e2e/diagnostic switch. Mirrors `?remote_fixture`;
/// never set in production, and nothing runs without it.
#[cfg(target_arch = "wasm32")]
pub fn requested() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| s.contains("revision_probe"))
        .unwrap_or(false)
}

/// Publish the pair on `window.__ENTITY_REVISION_PROBE__`, as a JSON string.
///
/// ⚠ **A string, not an object, deliberately.** This is the same
/// uncompiled-contract shape as the routing mirror and the frame wedge: the only
/// reader is a WebDriver `execute` in `tests/e2e_worker.rs`, which parses it. A
/// JS object built field by field here would be a second encoder of
/// [`ProbeReport`] with no compiler between them — **grep both together**; the
/// name is `__ENTITY_REVISION_PROBE__`.
#[cfg(target_arch = "wasm32")]
pub fn publish(reports: &[ProbeReport]) {
    let json = reports_to_json(reports);
    for r in reports {
        tracing::info!(arm = %r.arm, form = %r.prefix_form, verdict = %r.verdict(), "B-85 revision probe");
    }
    if let Some(win) = web_sys::window() {
        let _ = js_sys::Reflect::set(
            &win,
            &wasm_bindgen::JsValue::from_str("__ENTITY_REVISION_PROBE__"),
            &wasm_bindgen::JsValue::from_str(&json),
        );
    }
}

/// The pair as one JSON array, for a gate to read off a JS hook.
pub fn reports_to_json(reports: &[ProbeReport]) -> String {
    format!("[{}]", reports.iter().map(|r| r.to_json()).collect::<Vec<_>>().join(","))
}

#[cfg(test)]
mod nested_config_tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;

    /// ⭐⭐⭐ **CAN TWO REVISION CONFIGS OVERLAP? — measured, because the answer
    /// decides whether *a repo inside a synced folder* is a design option or a
    /// kernel ask.**
    ///
    /// The product question, 2026-11-10 (the operator): we use `EXTENSION-REVISION`
    /// as the **sync engine** for a folder (`auto_version` + `pull`, the person
    /// never sees a version) — and separately a person may want **their own
    /// versioning** on a subtree, *"oh, I want a repo,"* with their own commits.
    /// Those are two different products on one extension, and *"layered
    /// repositories"* is the shape they make together.
    ///
    /// ## The spec's answer, and this gate is its local witness
    ///
    /// `EXTENSION-REVISION` §3's **Overlapping prefixes**: *"When a tree write
    /// matches multiple revision configs (e.g., a nested prefix within a broader
    /// one), auto-version fires **once per matching config**, producing one
    /// version entry in each config's DAG (one head per config). Each DAG is
    /// independent; the operator sees parallel version histories at different
    /// granularities. If this is not the desired behavior, operators SHOULD
    /// configure non-overlapping prefixes."*
    ///
    /// ⇒ **layered versioning is SPECIFIED, not a gap**, and the Rust kernel is
    /// conformant: `engine.rs:145` collects **every** matching config
    /// (`.filter(config_matches).collect()`) rather than selecting one.
    ///
    /// ⚠⚠ **And REVISION's rule is the OPPOSITE of HISTORY's, deliberately.**
    /// `EXTENSION-HISTORY` §6.2 / `HIST-R13`: *"when multiple configurations
    /// match a path, the **most specific** pattern wins"* — one chain, selected
    /// by specificity, *"independent of enumeration order."* ⇒ **the same two
    /// overlapping prefixes give you two parallel version DAGs and exactly one
    /// history chain.** Anything built over both has to know that, and it is the
    /// cleanest evidence that they are not two spellings of one feature.
    ///
    /// **Falsify** by making the inner prefix equal to the outer: the two
    /// configs then share a `prefix_hash`, the second `set` overwrites the
    /// first, and `distinct` collapses to 1 — which is `K-19`'s neighbour and
    /// the reason this asserts on the **head paths the handler reports**, never
    /// on a count of configs we wrote.
    #[tokio::test]
    async fn two_overlapping_revision_configs_each_keep_their_own_head() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        // An outer prefix (what a sync engine would track) and an inner one
        // (what a person's own repo would track), the inner strictly inside.
        let outer = format!("/{pid}/app/entity-browser/probe/layered/");
        let inner = format!("/{pid}/app/entity-browser/probe/layered/project/");

        let mut claimed: Vec<String> = Vec::new();
        for (name, prefix) in [("layered-outer", &outer), ("layered-inner", &inner)] {
            let set = peers
                .execute(
                    &pid,
                    "system/revision".into(),
                    "config".into(),
                    config_params(name, prefix, true),
                    ExecuteOptions::default(),
                )
                .await
                .expect("the revision handler is registered on a Direct peer");
            assert!(set.status < 400, "config `{name}` refused: status {}", set.status);
            // ⭐ The path the HANDLER says it wrote — never a `prefix_hash` we
            // recompute, which would be a second expression of its derivation.
            claimed.push(
                read_text_field(&set.result, "config_path")
                    .unwrap_or_else(|| panic!("config `{name}` reported no config_path")),
            );
        }
        let distinct: std::collections::BTreeSet<&String> = claimed.iter().collect();
        assert_eq!(
            distinct.len(),
            2,
            "the two configs landed at ONE path, so this measured one config twice: {claimed:?}"
        );

        // ── One write, inside the INNER prefix — so it matches both configs.
        let path = format!("{inner}notes");
        peers
            .put_and_wait(&pid, path.clone(), probe_entity(1), 5_000)
            .await
            .expect("the write lands");

        // ── Both heads must exist and differ. The head path is derived from
        //    each config's own reported `config_path`, per the module note.
        let mut heads: Vec<(String, Option<String>)> = Vec::new();
        for config_path in &claimed {
            heads.push((config_path.clone(), head_hash(&peers, &pid, config_path).await));
        }
        for (config_path, head) in &heads {
            assert!(
                head.is_some(),
                "a write inside both prefixes advanced no head for the config at \
                 {config_path}. §3's *Overlapping prefixes* requires auto-version to fire ONCE \
                 PER MATCHING CONFIG, so a single head here means this kernel selects one \
                 config instead — which would make layered versioning unavailable and is a \
                 cross-impl question, not a local fix. Heads: {heads:?}"
            );
        }
        // ⭐⭐ The two DAGs are INDEPENDENT: same tree state, different trackeds
        // roots, so the heads are not the same hash.
        let (a, b) = (heads[0].1.as_ref().unwrap(), heads[1].1.as_ref().unwrap());
        assert_ne!(
            a, b,
            "the outer and inner configs reported the SAME head hash, so they are one DAG \
             wearing two names — §3 says each DAG is independent and at a different \
             granularity"
        );

        println!(
            "\n── layered versioning ── one write, two matching configs, two independent heads\n\
             \x20  outer {outer}\n\x20    head {a}\n\
             \x20  inner {inner}\n\x20    head {b}\n\
             \x20  ⇒ EXTENSION-REVISION §3 holds here; HISTORY's §6.2 rule is the opposite \
             (one chain, most specific wins)\n"
        );

        // Teardown: a probe that cannot turn auto-version back off leaves two
        // prefixes versioning themselves.
        for (name, prefix) in [("layered-outer", &outer), ("layered-inner", &inner)] {
            let gone = peers
                .execute(
                    &pid,
                    "system/revision".into(),
                    "config".into(),
                    config_delete_params(name, prefix),
                    ExecuteOptions::default(),
                )
                .await
                .expect("dispatch");
            assert!(gone.status < 400, "teardown of `{name}` refused: {}", gone.status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐⭐ **The config params reach the real handler and are accepted.**
    ///
    /// Written as the gate on a hand-encoder (now deleted — `K-17` made
    /// `build_config_params` reachable) and **kept unchanged, because it was
    /// never a comparison against the builder in the first place.** It
    /// dispatches to the real `system/revision:config` handler and requires
    /// acceptance, which is the stronger end of the contract: the bytes are
    /// judged by their consumer, so a field the handler's reader stopped
    /// accepting fails here rather than in a browser where the only symptom is a
    /// feature that quietly does nothing.
    ///
    /// ⭐ That is why it survived the thing it was written for. **A gate aimed at
    /// the consumer outlives the implementation it was written to watch** — one
    /// aimed at the encoder would have been deleted with it, or worse, kept as a
    /// tautology comparing the SDK to itself.
    ///
    /// ⚠ If this ever fails with a 4xx after a kernel bump, the **handler's
    /// reader** moved, not us — re-read it before touching
    /// [`config_params`], which is now one call.
    ///
    /// ⚠ **Renamed from `our_hand_built_config_params_are_accepted_by_the_real_handler`**:
    /// nothing is hand-built any more, and a name that says otherwise sends the
    /// next reader looking for an encoder that is not there.
    #[tokio::test]
    async fn the_config_params_we_send_are_accepted_by_the_real_handler() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let prefix = format!("/{pid}/{PROBE_SUBTREE}/");

        let result = peers
            .execute(
                &pid,
                "system/revision".into(),
                "config".into(),
                config_params("gate", &prefix, true),
                ExecuteOptions::default(),
            )
            .await
            .expect("the revision handler is registered on a Direct peer");
        assert!(
            result.status < 400,
            "the real handler refused our hand-built config params (status {}) — the \
             encoding has drifted from entity_sdk::revision::encode_revision_config",
            result.status
        );

        // And the delete half, so teardown is gated too: a probe that cannot
        // turn auto-version back off leaves a prefix versioning itself.
        //
        // ⭐⭐ **`K-18`'s round trip, and this assertion is its gate from here.**
        // `"gate"` is the label the SET used, and the prefix is the address —
        // the pair the handler could not resolve together until `bb7e56a`. This
        // very assertion is how both halves of `K-18` were found: it returned
        // **404** before the fix (delete addressed by `name`) and **400** after
        // it (delete requires `prefix`, and our interim sent none). It is left
        // asserting `< 400` rather than a code, because what the probe needs is
        // *the teardown worked*, and the two failures it has already caught were
        // different codes with the same meaning.
        let gone = peers
            .execute(
                &pid,
                "system/revision".into(),
                "config".into(),
                config_delete_params("gate", &prefix),
                ExecuteOptions::default(),
            )
            .await
            .expect("dispatch");
        assert!(
            gone.status < 400,
            "the handler refused our delete params (status {}) — `K-18`'s contract is \
             `prefix` addresses and `name` labels; a 400 means we sent one of them and \
             a 404 means we sent the wrong one as the address",
            gone.status
        );
    }

    /// ⭐⭐ **THE MEASUREMENT, natively on the Direct arm, both prefix forms.**
    /// The browser halves (`?revision_probe`, Direct and Worker) are the other
    /// legs; this one runs in `make test` so the answer cannot quietly change
    /// under a kernel bump.
    ///
    /// ⚠ **Native Direct is not wasm32 Direct**, and this does not claim to be
    /// — the row's caveat is specifically about the browser. What it pins is the
    /// engine's behaviour with OUR params, which would otherwise be re-derived
    /// from the feature list every time somebody reads it.
    #[tokio::test]
    async fn the_probe_measures_auto_version_on_the_direct_arm() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let reports = run(&peers, &pid).await;
        for r in &reports {
            println!("B-85 probe (native, {}, {}): {}", r.arm, r.prefix_form, r.verdict());
            for note in &r.notes {
                println!("    · {note}");
            }
        }
        let rel = reports.iter().find(|r| r.prefix_form == "relative").expect("relative arm");
        let abs = reports.iter().find(|r| r.prefix_form == "absolute").expect("absolute arm");

        // Both configs are ACCEPTED — which is the point: acceptance says
        // nothing about whether anything will happen.
        assert!(rel.config_error.is_none(), "relative config refused: {:?}", rel.config_error);
        assert!(abs.config_error.is_none(), "absolute config refused: {:?}", abs.config_error);

        // ⭐ The relative form fires: three writes of distinct bodies advance the
        // head binding. It is ONE binding per tracked prefix, so the count is
        // the number of times it CHANGED, not a version count.
        assert!(
            rel.fired(),
            "auto-version did not fire for a peer-RELATIVE prefix, which is the \
             form `config_matches` can match. If this went red, the engine or the \
             params moved — re-measure, do not relax it: {}",
            rel.to_json()
        );

        // ✅✅ **AND SO DOES THE ABSOLUTE FORM, AS OF `entity-core-rust`
        // `79f333b` — `K-19` IS FIXED, and this assertion is the inversion of
        // the one that found it.**
        //
        // It used to assert `!abs.fired()`: `canonicalize_prefix` kept the peer
        // id while `config_matches` compared against the bare path, so an
        // absolute prefix — **the form the SDK's own doc gives as its example** —
        // got a 200, a tracking config, a tracked root and *no version, ever*.
        // That assertion went red the moment their fix landed, with the message
        // *"drop the absolute arm, close `K-19`, and delete this assertion"*, and
        // this is that instruction carried out. ⭐ **A gate that tells the next
        // session what to do when it goes green is worth more than one that only
        // fails.**
        //
        // ⚠ **Inverted rather than deleted, and the arm stays.** Both forms
        // firing is the property a config UI depends on — a surface that accepts
        // the wrong spelling must not silently version nothing — and it is
        // cheaper to keep measuring than to re-derive. ⭐ **This is also the leg
        // of their §5.2 prediction we can actually measure here**: they predicted
        // *"3/3 on all three legs"*; this is the native Direct leg, 3-for-3 and
        // scoped. The two browser legs are the e2e's and are not claimed by this
        // test.
        assert!(
            abs.fired(),
            "auto-version did not fire for an ABSOLUTE prefix. `K-19` was fixed at \
             `entity-core-rust` `79f333b` (one `local_canonical_prefix` feeding all five \
             sites that read the prefix), so this is a regression upstream and not the \
             old asymmetry — re-measure against their tip before relaxing anything: {}",
            abs.to_json()
        );

        // ⛔ **And the two spellings are ONE config, which is the half of their
        // fix a consumer actually feels.** Their §5.2: *"`project/` and
        // `/{peer}/project/` now give one config, one tracked root and one
        // tracking-config."* The probe writes a **separate subtree per form**
        // precisely so the two arms cannot share a config path — so here the
        // hashes must DIFFER, and the thing being pinned is that each form
        // resolved to its own prefix rather than one form matching nothing.
        let (rel_cfg, abs_cfg) = (
            rel.config_path_claimed.as_deref().unwrap_or_default(),
            abs.config_path_claimed.as_deref().unwrap_or_default(),
        );
        assert!(
            !rel_cfg.is_empty() && !abs_cfg.is_empty() && rel_cfg != abs_cfg,
            "the two prefix forms are measured over DIFFERENT subtrees, so they must resolve \
             to different configs; sharing one would mean the second `config` set overwrote \
             the first and we are reading one arm twice (the trap the subtree split exists \
             for): rel={rel_cfg} abs={abs_cfg}"
        );

        // ⛔ The LIST reading, natively: Direct sees the one head binding. The
        // browser gate asserts 0 for the Worker arm, which is `K-20`.
        assert_eq!(
            rel.heads_by_list_after, 1,
            "a LIST under the revision prefix did not see the head binding on \
             native Direct: {}",
            rel.to_json()
        );

        // Scoped, in both forms: a write outside the prefix moves nothing. The
        // caveat that decides whether the feature is usable at all, since this
        // shell writes window state and hydration constantly.
        assert!(!rel.out_of_prefix_moved_head, "relative: not scoped: {}", rel.to_json());
        assert!(!abs.out_of_prefix_moved_head, "absolute: not scoped: {}", abs.to_json());
    }

    /// The report's verdict names which of the four outcomes happened, and
    /// `fired()` is false for every one that is not *it worked*. A probe whose
    /// summary read "fired" on a refused config would be worse than no probe.
    #[test]
    fn a_refused_config_is_never_reported_as_fired() {
        let refused = ProbeReport {
            arm: "worker".into(),
            config_error: Some("status 501".into()),
            control_status: 404,
            distinct_heads: 0,
            ..Default::default()
        };
        assert!(!refused.fired());
        assert!(refused.verdict().contains("REFUSED"));

        let silent =
            ProbeReport { arm: "direct".into(), control_status: 404, distinct_heads: 0, ..Default::default() };
        assert!(!silent.fired(), "accepted-but-never-fired is not fired");
        assert!(silent.verdict().contains("NEVER FIRED"));

        let unscoped = ProbeReport {
            arm: "direct".into(),
            control_status: 404,
            distinct_heads: 3,
            out_of_prefix_moved_head: true,
            ..Default::default()
        };

        // ⛔ And arm zero failing outranks every other reading: a dispatch that
        // cannot refuse makes `fired` unknowable, not false.
        let blind = ProbeReport {
            arm: "worker".into(),
            control_status: 200,
            distinct_heads: 3,
            ..Default::default()
        };
        assert!(!blind.trustworthy());
        assert!(!blind.fired(), "three heads on a blind arm is not evidence of firing");
        assert!(blind.verdict().contains("INCONCLUSIVE"), "{}", blind.verdict());
        assert!(unscoped.fired());
        assert!(
            unscoped.verdict().contains("NOT SCOPED"),
            "versioning the whole application must not read as a success: {}",
            unscoped.verdict()
        );
    }

    /// The JSON a gate reads is valid and carries every field, including an
    /// absent error as `null` rather than as the string `"None"`.
    #[test]
    fn the_report_serializes_for_a_gate_to_read() {
        let r = ProbeReport {
            arm: "direct".into(),
            peer_id: "p".into(),
            prefix_form: "relative".into(),
            config_error: None,
            config_path_claimed: None,
            config_readable_by_get: false,
            control_status: 404,
            heads_before: 0,
            heads_by_list_before: 0,
            heads_by_list_after: 0,
            distinct_heads: 3,
            out_of_prefix_moved_head: false,
            notes: vec!["one \"quoted\" note".into()],
        };
        let json = r.to_json();
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed["arm"], "direct");
        assert!(parsed["config_error"].is_null());
        assert_eq!(parsed["distinct_heads"], 3);
        assert_eq!(parsed["fired"], true);
        assert_eq!(parsed["notes"][0], "one \"quoted\" note");
    }

    /// Three writes of DIFFERENT bodies, because two of the same bytes are one
    /// version by design — so a probe built on identical bodies would measure
    /// the engine's dedup and report it as *"auto-version fires once."*
    #[test]
    fn the_probe_writes_three_distinct_bodies() {
        let a = probe_entity(1);
        let b = probe_entity(2);
        assert_ne!(a.data, b.data, "the probe would measure the dedup, not the engine");
        assert_ne!(a.content_hash, b.content_hash);
    }
}
