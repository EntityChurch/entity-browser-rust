//! The file verbs (P6): pull, offer, withdraw, save, download and upload, with
//! the pull report handle and the one offer path they share.
//! An `impl EntityApp` block in a child module (`PLAN-2026-11-20-a` P6), so the
//! fields stay private.

#[cfg(target_arch = "wasm32")]
use super::*;

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// Pull the selected file, whichever way its peer serves it, and save it.
    ///
    /// The `match` is the *only* place the two kinds of serving peer diverge
    /// after the model decided — a share `read` (native peer, real directory)
    /// or the content-closure walk (browser peer, hash-addressed offer). The
    /// window, the row and the button are identical for both.
    pub(super) fn handle_pull_file(&self, pid: String, target: String, plan: crate::shell::action::PullPlan, keep: bool) {
        use crate::shell::action::PullPlan;
        // The Pull card's own report of THIS press (B-13): the button disables
        // while it runs and a failure lands next to it, not only in the Results
        // pane at the bottom of the window.
        let report = self.pull_report(&target, plan.filename());
        report.start();
        let keep_to = keep.then(|| self.peer_manager.dispatch_handle(&pid)).flatten();
        if keep && keep_to.is_none() {
            let why = crate::domain::files::file_offer::not_routed_message(&pid);
            self.writers.event_log.log(format!("✗ keep → {why}"));
            report.failed(&why);
            return;
        }
        let finish = self.pull_finisher(keep_to, Some(report.clone()));
        match plan {
            PullPlan::Share { path, filename } => {
                self.handle_download_file(pid, format!("entity://{target}/local/files"), path, filename, finish, Some(report))
            }
            PullPlan::Offer { blob_hex, filename } => {
                let log = self.writers.event_log.clone();
                log.log(format!("↓ pulling {} from {}...", filename, crate::shell::views::short_pid(&target)));
                let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
                    log.log(format!("✗ pull {filename} → local peer {pid} is not routed"));
                    report.failed(&crate::domain::files::file_offer::not_routed_message(&pid));
                    return;
                };
                let blob = match crate::domain::files::file_offer::hash_from_id(&blob_hex) {
                    Ok(h) => h,
                    Err(e) => {
                        log.log(format!("✗ pull {filename} → unreadable content id: {e}"));
                        report.failed(&crate::i18n::t(
                            "filetransfer.pull_bad_content_id",
                            &[("why", &e)],
                        ));
                        return;
                    }
                };
                // Progress, because a closure walk is N round trips and the
                // whole of it happens between "↓ pulling" and "✓ saved". One
                // line per batch (`file_offer::FETCH_BATCH` chunks ≈ 4 MiB), and the first fires as
                // soon as the blob names its chunks — so the user learns the
                // size of the job before waiting for it. `last` suppresses the
                // repeat when a batch adds nothing (the stall path reports
                // itself, loudly, a moment later).
                let progress_log = log.clone();
                let progress_name = filename.clone();
                let progress_report = report.clone();
                let mut last = 0usize;
                let progress = move |held: usize, total: usize| {
                    if held == last && held != 0 {
                        return;
                    }
                    last = held;
                    progress_log.log(format!("↓ {progress_name} — {held}/{total} chunks"));
                    progress_report.progress(held, total);
                };
                let progress = std::cell::RefCell::new(progress);
                wasm_bindgen_futures::spawn_local(async move {
                    let on_progress = |held, total| (progress.borrow_mut())(held, total);
                    match crate::domain::files::file_offer::pull_offer_with(&dispatch, &target, &blob, on_progress)
                        .await
                    {
                        Ok(bytes) => finish(filename, bytes),
                        Err(e) => {
                            log.log(format!("✗ pull {filename} → {e}"));
                            report.failed(&e.to_string());
                        }
                    }
                });
            }
        }
    }

    /// The Pull card's report handle for one press: the slot, and the dirty
    /// flags of every open window that renders it. Waking is not optional — the
    /// outcome lives in memory precisely so it never becomes a tree entity, so
    /// no write fires and no subscription fires (`handle_offer_file`'s lesson).
    fn pull_report(&self, target: &str, filename: &str) -> PullReport {
        PullReport {
            attempt: self.attempts.pull.clone(),
            watchers: self
                .window_manager
                .windows
                .iter()
                .filter(|w| w.open && w.view.type_name() == "File Transfer") // i18n-ignore — stable type identifier
                .map(|w| w.view.watch().flag())
                .collect(),
            target: target.to_string(),
            filename: filename.to_string(),
        }
    }

    /// Publish a file this device is willing to serve (`crate::domain::files::file_offer`).
    ///
    /// No target: an offer is made to *whoever may read us*, not pushed at one
    /// peer — which is why this handler names no `entity://` URI and does not
    /// care whether anybody is connected right now. The manifest write dirties
    /// the offers prefix, so the window's own "you are offering" list repaints
    /// through its subscription; nothing here pokes the view.
    ///
    /// The size ceiling lives in the model (`crate::base::bytes::MAX_OFFER_BYTES`), not
    /// here — the Shell verb must be refused on the same terms as the window.
    pub(super) fn handle_offer_file(&self, pid: String, filename: String, bytes: Vec<u8>) {
        let log = self.writers.event_log.clone();
        let len = bytes.len() as u64;
        // The window-visible outcome of THIS press. The Results pane below it
        // gets the same lines, but a pane at the bottom of the window is not
        // where anyone is looking on a phone — which is how every failure mode
        // of this button arrived as "I hit it and nothing happened" (D13).
        let attempt = self.attempts.offer.clone();
        // Waking the window is not optional: this outcome lives in memory
        // precisely so it never becomes a tree entity, so no write fires and no
        // subscription fires. Success would repaint anyway (the offer manifest
        // dirties the prefix this window watches) — a FAILURE would not, which
        // is exactly the case that must be visible. Same lesson, same shape as
        // `handle_connect_peer`.
        let watchers: Vec<crate::adapters::entity::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && shows_own_files(w.view.type_name()))
            .map(|w| w.view.watch().flag())
            .collect();
        let wake = move |flags: &[crate::adapters::entity::window_watch::DirtyFlag]| {
            for f in flags {
                f.mark();
            }
        };

        let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
            let why = crate::domain::files::file_offer::not_routed_message(&pid);
            log.log(format!("✗ offer {filename} → local peer {pid} is not routed"));
            attempt.set_failed(&filename, &why);
            wake(&watchers);
            return;
        };
        attempt.set_preparing(&filename);
        wake(&watchers);
        // State the shape of the work before starting it: chunking and ingest
        // are one synchronous pass with nothing to report from inside, so the
        // count is the only honest progress an offer has.
        log.log(format!(
            "↑ offering {} ({}, ~{} chunks)…",
            filename,
            crate::base::bytes::human_bytes(len),
            crate::domain::files::file_offer::chunk_estimate(len)
        ));
        // The generalized row is a plain write, so it rides the same spawned
        // task — no deferral needed. Its grant is authored by
        // `share_sync`'s reconcile, which this write dirties.
        let share_writer = self.peer_manager.writer_handle_for(&pid);
        wasm_bindgen_futures::spawn_local(offer_and_publish(
            dispatch, share_writer, pid, filename, bytes, log, attempt, watchers,
        ));
    }

    /// Offer one of the files an app kept privately (`Action::OfferKeptFile`) —
    /// the deliberate act that shares it. Reads the bytes from the private store
    /// and runs the ordinary offer path, with **no app source** on the offer: an
    /// offer naming an app is one `kept_files::TakeBack` takes back, because by
    /// construction nobody chose it.
    pub(super) fn handle_offer_kept_file(&self, pid: String, file_id: String, filename: String, store: crate::domain::files::user_files::PrivateStore) {
        let log = self.writers.event_log.clone();
        let attempt = self.attempts.offer.clone();
        let watchers: Vec<crate::adapters::entity::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && shows_own_files(w.view.type_name()))
            .map(|w| w.view.watch().flag())
            .collect();
        let fail = |why: String| {
            log.log(format!("✗ offer {filename} → {why}"));
            attempt.set_failed(&filename, &why);
            for f in &watchers {
                f.mark();
            }
        };
        let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
            return fail(crate::domain::files::file_offer::not_routed_message(&pid));
        };
        let blob = match crate::domain::files::file_offer::hash_from_id(&file_id) {
            Ok(h) => h,
            Err(e) => return fail(e),
        };
        attempt.set_preparing(&filename);
        for f in &watchers {
            f.mark();
        }
        let share_writer = self.peer_manager.writer_handle_for(&pid);
        wasm_bindgen_futures::spawn_local(async move {
            // Each of the store's namespaces in turn (`B-187`, never empty); the
            // first one's error is the one reported.
            let namespaces = store.namespaces();
            let mut read = crate::domain::files::file_offer::read_own_in(&dispatch, &namespaces[0], &blob).await;
            for ns in &namespaces[1..] {
                if read.is_ok() {
                    break;
                }
                if let Ok(bytes) = crate::domain::files::file_offer::read_own_in(&dispatch, ns, &blob).await {
                    read = Ok(bytes);
                }
            }
            match read {
                Ok(bytes) => {
                    offer_and_publish(dispatch, share_writer, pid, filename, bytes, log, attempt, watchers).await
                }
                Err(why) => {
                    log.log(format!("✗ offer {filename} → {why}"));
                    attempt.set_failed(&filename, &why);
                    for f in &watchers {
                        f.mark();
                    }
                }
            }
        });
    }

    /// Stop listing one of our own offers. Fire-and-forget through the writer
    /// (the removal dirties the same prefix the window watches), and worded as
    /// what it is: the listing goes, the bytes stay reachable by content id for
    /// anyone who already has one (`file_offer::withdraw_offer`).
    pub(super) fn handle_withdraw_offer(&self, pid: String, offer_id: String, filename: String) {
        let log = self.writers.event_log.clone();
        let Some(writer) = self.peer_manager.writer_handle_for(&pid) else {
            log.log(format!("✗ stop offering {filename} → local peer {pid} is not routed"));
            return;
        };
        // All three removals — the manifest, the generalized share row, and the
        // offer-LIST share if this was the last offer. One expression, in
        // `file_offer`, because the Sharing window reaches the same rule.
        crate::domain::files::file_offer::withdraw_offer_fully(&self.peer_manager, &writer, &pid, &offer_id);
        log.log(format!(
            "✓ stopped offering {filename} (already-shared content ids still resolve)"
        ));
    }

    /// Save one of our own offers to this device (`Action::SaveOwnOffer`).
    ///
    /// The outcome goes to the card's status slot as well as the event log, for
    /// the reason `handle_offer_file` gives: on a phone the Results pane is not
    /// where anyone is looking. Success is the download itself.
    ///
    /// `kept`: the file is one an app kept privately (`crate::domain::files::kept_files`), read
    /// from that store; otherwise one of our offers.
    /// `store`: the private store holding the bytes, or `None` for an offer.
    pub(super) fn handle_save_own_offer(&self, pid: String, offer_id: String, filename: String, store: Option<crate::domain::files::user_files::PrivateStore>) {
        let log = self.writers.event_log.clone();
        let attempt = self.attempts.offer.clone();
        let watchers: Vec<crate::adapters::entity::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && shows_own_files(w.view.type_name()))
            .map(|w| w.view.watch().flag())
            .collect();
        let wake = move |flags: &[crate::adapters::entity::window_watch::DirtyFlag]| {
            for f in flags {
                f.mark();
            }
        };
        let fail = |why: String| {
            log.log(format!("✗ save {filename} → {why}"));
            attempt.set_save_failed(
                &filename,
                &crate::i18n::t("filetransfer.save_failed", &[("name", &filename), ("why", &why)]),
            );
            wake(&watchers);
        };
        let Some(dispatch) = self.peer_manager.dispatch_handle(&pid) else {
            fail(crate::domain::files::file_offer::not_routed_message(&pid));
            return;
        };
        let blob = match crate::domain::files::file_offer::hash_from_id(&offer_id) {
            Ok(h) => h,
            Err(e) => {
                fail(e);
                return;
            }
        };
        attempt.set_saving(&filename);
        wake(&watchers);
        wasm_bindgen_futures::spawn_local(async move {
            // A batch at a time into the download's parts: the file is never
            // whole in wasm (`B-153` P3b-2).
            // Each of the store's namespaces in turn (`B-187`): a folder's own,
            // then the legacy one. A walk that fails writes no download.
            let namespaces = store.map_or_else(|| vec![crate::domain::files::file_offer::NAMESPACE.to_string()], |s| s.namespaces());
            let mut outcome = Err(String::new());
            for (i, ns) in namespaces.iter().enumerate() {
                let tried =
                    crate::domain::files::file_offer::save_to_device(&dispatch, crate::domain::files::file_offer::Holder::Local, ns, &blob, &filename, |_, _| {})
                        .await;
                if tried.is_ok() || i == 0 {
                    outcome = tried;
                }
                if outcome.is_ok() {
                    break;
                }
            }
            match outcome {
                Ok(n) => {
                    log.log(format!("✓ saved {filename} to this device ({n} bytes)"));
                    tracing::info!(file = %filename, bytes = n, "saved to this device");
                    attempt.set_saved(&filename, n);
                }
                Err(why) => {
                    log.log(format!("✗ save {filename} → {why}"));
                    attempt.set_save_failed(
                        &filename,
                        &crate::i18n::t("filetransfer.save_failed", &[("name", &filename), ("why", &why)]),
                    );
                }
            }
            wake(&watchers);
        });
    }

    /// Where pulled bytes go: the browser's downloads, or — with a dispatch
    /// handle — My files. One function for every pull, so no two of them word
    /// the outcome differently.
    pub(super) fn pull_finisher(
        &self,
        keep_to: Option<crate::adapters::entity::dispatch_handle::DispatchHandle>,
        report: Option<PullReport>,
    ) -> impl Fn(String, Vec<u8>) + 'static {
        let log = self.writers.event_log.clone();
        move |filename: String, bytes: Vec<u8>| {
            let n = bytes.len();
            match keep_to.clone() {
                Some(dispatch) => {
                    let log = log.clone();
                    let report = report.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        // ⭐ `S-2`: a kept pull is a file at the root of My
                        // files — one of the person's folders, never the legacy
                        // `user-file`. Same name again is a new version of it.
                        let kept = async {
                            let label = crate::i18n::t("files.place_hub", &[]);
                            let root = crate::domain::files::person_files::ensure_root_folder(&dispatch, &label).await?;
                            let rel = crate::domain::files::user_files::clean_name(&filename);
                            crate::domain::files::person_files::place_bytes(&dispatch, &root, &rel, &bytes, None, None, None).await
                        };
                        match kept.await {
                            Ok(_) => {
                                log.log(format!("✓ kept {filename} in the Files Hub ({n} bytes)"));
                                report.iter().for_each(PullReport::done);
                            }
                            Err(e) => {
                                log.log(format!("✗ keep {filename} → {e}"));
                                report.iter().for_each(|r| r.failed(&e.to_string()));
                            }
                        }
                    });
                }
                None => match crate::adapters::entity::ops::download::save_bytes(&filename, &bytes) {
                    Ok(()) => {
                        log.log(format!("✓ saved {filename} ({n} bytes)"));
                        report.iter().for_each(PullReport::done);
                    }
                    Err(e) => {
                        log.log(format!("✗ save {filename} → {e}"));
                        report.iter().for_each(|r| r.failed(&e.to_string()));
                    }
                },
            }
        }
    }

    /// Pull a file from `handler_uri` (`local/files:read` on `path`) and hand
    /// its bytes to `finish` ([`Self::pull_finisher`]: a download, or My files).
    /// Reuses the same execute path as `handle_execute` but captures the
    /// structured result (with its `included` blob/chunks) rather than
    /// logging only a summary. WASM-only.
    pub(super) fn handle_download_file(
        &self,
        pid: String,
        handler_uri: String,
        path: String,
        filename: String,
        finish: impl Fn(String, Vec<u8>) + 'static,
        report: Option<PullReport>,
    ) {
        let log = self.writers.event_log.clone();
        log.log(format!("↓ pulling {}...", path));

        // Dispatch liveness is the kernel's: a transport error on this execute
        // demotes the peer to `suspect` in the read-model (the app no longer
        // guesses reachability from the outcome).
        let fut = crate::adapters::entity::ops::execute(&self.peer_manager, crate::adapters::entity::ops::ExecuteRequest {
            peer_id: pid,
            handler_uri,
            operation: "read".into(),
            params: None,
            resource: Some(path.clone()),
        });
        wasm_bindgen_futures::spawn_local(async move {
            match fut.await {
                Ok(resp) => {
                    // A handler-level error (e.g. 404) comes back as Ok with a
                    // non-OK status; surface it loudly rather than trying to
                    // reassemble an error entity.
                    if resp.result.status != entity_handler::STATUS_OK {
                        log.log(format!("✗ pull {} → {}", path, resp.summary));
                        report.iter().for_each(|r| r.failed(&resp.summary));
                        return;
                    }
                    match crate::adapters::entity::ops::download::materialize(&resp.result) {
                        Ok(bytes) => finish(filename, bytes),
                        Err(e) => {
                            log.log(format!("✗ save {} → {}", filename, e));
                            report.iter().for_each(|r| r.failed(&e.to_string()));
                        }
                    }
                }
                Err(e) => {
                    log.log(format!("✗ pull {} → {}", path, e));
                    report.iter().for_each(|r| r.failed(&e.to_string()));
                }
            }
        });
    }

    /// Push `bytes` up to `handler_uri` as `local/files:write` on `path`.
    /// The handler chunks the bytes and writes the file to the peer's
    /// disk (DOMAIN-LOCAL-FILES §4.3) — the phone→desktop upload. WASM-only.
    pub(super) fn handle_upload_file(&self, pid: String, handler_uri: String, path: String, bytes: Vec<u8>, window_id: crate::shell::windowing::window::WindowId) {
        let log = self.writers.event_log.clone();
        let len = bytes.len();
        log.log(format!("↑ uploading {} ({} bytes)...", path, len));

        // S5 write-refresh: on a confirmed upload, re-list the initiating
        // window's share so the new file appears without a manual Refresh. We
        // enqueue a `ft_refresh` WindowEvent into the shared action sink (drained
        // next frame) rather than touching the view here — same mechanism the
        // window's own Refresh button uses.
        let refresh_handle = self
            .dom
            .as_ref()
            .map(|d| (d.action_sink(), d.repaint_handle()));
        // Write params: a single `bytes` field the handler decodes via
        // WriteRequestData::from_params. The params entity type is not
        // inspected by the handler; only the fields are read.
        let params_data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "bytes" => entity_ecf::Value::Bytes(bytes)
        });
        let params = match entity_entity::Entity::new("app/entity-browser/upload", params_data) {
            Ok(e) => Some(e),
            Err(e) => {
                log.log(format!("✗ upload {} → build params: {}", path, e));
                return;
            }
        };

        let write_fut = crate::adapters::entity::ops::execute(
            &self.peer_manager,
            crate::adapters::entity::ops::ExecuteRequest {
                peer_id: pid.clone(),
                handler_uri: handler_uri.clone(),
                operation: "write".into(),
                params,
                resource: Some(path.clone()),
            },
        );
        // Read-back verification: a `read` of the same path, dispatched only
        // after the write reports OK. If the write truly landed on the peer
        // this returns the bytes; if the "confirmed" 200 was synthetic (write
        // not actually forwarded/persisted) this 404s — turning an ambiguous
        // "says OK but no file" into a definitive signal. Built eagerly (the
        // future is `'static` and dispatches at await time), awaited after.
        let verify_fut = crate::adapters::entity::ops::execute(
            &self.peer_manager,
            crate::adapters::entity::ops::ExecuteRequest {
                peer_id: pid,
                handler_uri,
                operation: "read".into(),
                params: None,
                resource: Some(path.clone()),
            },
        );
        wasm_bindgen_futures::spawn_local(async move {
            let write_result = write_fut.await;
            match write_result {
                Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                    let msg = format!("✓ FILE-XFER uploaded {} ({} bytes) — backend confirmed", path, len);
                    tracing::info!("{}", msg);
                    log.log(msg);
                    // S5 write-refresh: the file just landed — re-list the share
                    // so it shows up without the user hitting Refresh.
                    if let Some((sink, repaint)) = &refresh_handle {
                        sink.borrow_mut().push(crate::shell::action::Action::WindowEvent {
                            window_id,
                            event: "ft_refresh".into(),
                            value: String::new(),
                        });
                        repaint();
                    }
                    // Now prove it's really there.
                    match verify_fut.await {
                        Ok(v) if v.result.status == entity_handler::STATUS_OK => {
                            let vmsg = format!("✓ FILE-XFER verified {} readable back ({})", path, v.summary.lines().next().unwrap_or("")); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                            tracing::info!("{}", vmsg);
                            log.log(vmsg);
                        }
                        Ok(v) => {
                            let vmsg = format!("✗ FILE-XFER VERIFY FAILED {} → write reported OK but read-back is {} — the write did NOT land on the peer", path, v.summary.lines().next().unwrap_or("")); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                            tracing::error!("{}", vmsg);
                            log.log(vmsg);
                        }
                        Err(e) => {
                            let vmsg = format!("✗ FILE-XFER VERIFY FAILED {} → read-back errored: {}", path, e); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                            tracing::error!("{}", vmsg);
                            log.log(vmsg);
                        }
                    }
                }
                // A handler-level rejection (403 read_only_root, 400 missing
                // bytes, …) comes back as Ok with a non-OK status. Surface it
                // at error level so it stands out RED in the tauri-run terminal
                // (greppable: "FILE-XFER") rather than getting lost in the log.
                Ok(resp) => {
                    let msg = format!("✗ FILE-XFER upload REJECTED {} → {}", path, resp.summary); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
                Err(e) => {
                    let msg = format!("✗ FILE-XFER upload FAILED {} → {}", path, e); // i18n-ignore — console diagnostic (greppable "FILE-XFER", dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        });
    }
}

/// One Pull press's report handle (`EntityApp::pull_report`): writes the slot and
/// wakes the File Transfer windows that render it. Every terminal path of a pull
/// calls exactly one of `done` / `failed`, or the button stays disabled for the
/// rest of the session.
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub(super) struct PullReport {
    attempt: crate::adapters::runtime::pull_attempt::PullAttempt,
    watchers: Vec<crate::adapters::entity::window_watch::DirtyFlag>,
    target: String,
    filename: String,
}

#[cfg(target_arch = "wasm32")]
impl PullReport {
    fn wake(&self) {
        for f in &self.watchers {
            f.mark();
        }
    }
    fn start(&self) {
        self.attempt.start(&self.target, &self.filename);
        self.wake();
    }
    fn progress(&self, held: usize, total: usize) {
        self.attempt.progress(&self.target, &self.filename, held, total);
        self.wake();
    }
    fn done(&self) {
        self.attempt.done(&self.target, &self.filename);
        self.wake();
    }
    fn failed(&self, why: &str) {
        self.attempt.failed(&self.target, &self.filename, why);
        self.wake();
    }
}

/// The windows an offer/save/keep press wakes: both surfaces that list this
/// device's own files (File Transfer's offers and kept files, and the Files
/// window). A handler that woke only one would leave the other showing a press
/// that never finished.
fn shows_own_files(type_name: &str) -> bool {
    matches!(type_name, "File Transfer" | "Files") // i18n-ignore — stable type identifiers, not UI text
}

/// Offer `bytes` under `filename` and publish its share row — the one offer path,
/// shared by a file a person picked (`handle_offer_file`) and a file an app kept
/// that the person chose to share (`handle_offer_kept_file`).
#[cfg(target_arch = "wasm32")]
#[allow(clippy::too_many_arguments)]
async fn offer_and_publish(
    dispatch: crate::adapters::entity::dispatch_handle::DispatchHandle,
    share_writer: Option<crate::adapters::entity::writer_handle::WriterHandle>,
    share_pid: String,
    filename: String,
    bytes: Vec<u8>,
    log: EventLogWriter,
    attempt: crate::adapters::runtime::offer_attempt::OfferAttempt,
    watchers: Vec<crate::adapters::entity::window_watch::DirtyFlag>,
) {
    let wake = |flags: &[crate::adapters::entity::window_watch::DirtyFlag]| {
        for f in flags {
            f.mark();
        }
    };
    match crate::domain::files::file_offer::offer_file(&dispatch, &filename, &bytes).await {
        Ok(offer) => {
            log.log(format!(
                "✓ offering {} ({}) — id {}",
                offer.name,
                crate::base::bytes::human_bytes(offer.size),
                offer.id()
            ));
            attempt.set_offered(&offer.name, offer.size);
            wake(&watchers);
            if let Some(writer) = share_writer {
                // Both share rows, the offer's and the offer LIST's (`B-102`).
                let now = crate::domain::share::now_epoch_ms();
                for e in crate::domain::files::file_offer::publish_offer_shares(&writer, &share_pid, &offer, now) {
                    tracing::warn!(error = %e, "offer share publish failed");
                }
            }
        }
        Err(e) => {
            log.log(format!("✗ offer {filename} → {e}"));
            attempt.set_failed(&filename, &e);
            wake(&watchers);
        }
    }
}
