//! Storage window DOM renderer — pure consumer of
//! [`StorageOutput`](crate::shell::views::storage::output::StorageOutput).
//!
//! Read-only dashboard: per hosted peer it shows the content-store blob count,
//! the live-path count, the approximate orphan gap, the save-state churn
//! highlight, and a per-top-level-prefix breakdown; plus the origin disk
//! estimate. The only interactive element is a Refresh button.

use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::storage::output::{BackendStoreView, EstimateUnavailable, OriginEstimate, PeerStorage, StorageOutput};

use web_sys::Element;

const CARD: &str = "background:var(--surface-sunken,#0a0a1a);border:1px solid \
    var(--border,#2a2a4e);border-radius:6px;padding:10px;margin:8px 0";
const STAT_ROW: &str =
    "display:flex;justify-content:space-between;gap:12px;font-size:13px;margin:2px 0";
/// A small heading over a list of stat rows inside a card.
const SUBHEAD: &str = "margin-top:6px;font-size:11px;color:var(--text-dim,#888)";
const BADGE: &str = "font-size:10px;font-weight:bold;padding:1px 6px;border-radius:8px;\
    background:var(--surface,#2a2a4e);color:var(--text-dim,#888);margin-inline-start:8px";

pub fn render(container: &Element, output: &StorageOutput, ctx: &DomCtx) {
    util::clear_children(container);

    let wrapper = util::create_element_with_class("div", "storage");
    wrapper.set_attribute("style", theme::SECTION).ok();

    // Header + Refresh.
    let header = util::create_element("div");
    header.set_attribute("style", theme::HEADER_ROW).ok();
    let h2 = util::create_element("h2");
    h2.set_attribute("style", "margin:0").ok();
    util::set_text(&h2, &crate::i18n::t("window.storage", &[]));
    util::append(&header, &h2);
    // Counts update live via subscription; this re-probes the disk estimate.
    let refresh = crate::shell::dom::components::button(
        ctx,
        &crate::i18n::t("storage.refresh", &[]),
        crate::shell::dom::components::ButtonKind::Small,
        crate::shell::views::storage::REFRESH_EVENT,
    );
    util::append(&header, &refresh);
    util::append(&wrapper, &header);

    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&hint, &crate::i18n::t("storage.append_only_hint", &[]));
    util::append(&wrapper, &hint);

    // Origin-wide disk estimate.
    match &output.estimate {
        Some(Ok(est)) => util::append(&wrapper, &origin_block(est)),
        Some(Err(why)) => util::append(&wrapper, &origin_unavailable(*why)),
        None => {}
    }

    // The native system backend's store — a remote peer over the pool, so it
    // isn't in the per-peer list below; surfaced over IPC (desktop only).
    if let Some(backend) = &output.backend {
        util::append(&wrapper, &backend_card(backend));
    }

    // Per-peer cards.
    if output.peers.is_empty() {
        let empty = util::create_element("p");
        empty.set_attribute("style", theme::HINT).ok();
        util::set_text(&empty, &crate::i18n::t("storage.no_peers", &[]));
        util::append(&wrapper, &empty);
    } else {
        for peer in &output.peers {
            util::append(&wrapper, &peer_card(peer));
        }
    }

    util::append(container, &wrapper);
}

fn origin_title() -> Element {
    let title = util::create_element("div");
    title.set_attribute("style", "font-weight:bold;font-size:13px;margin-bottom:4px").ok();
    util::set_text(&title, &crate::i18n::t("storage.origin_disk", &[]));
    title
}

fn origin_unavailable(why: EstimateUnavailable) -> Element {
    let block = util::create_element("div");
    block.set_attribute("style", CARD).ok();
    block.set_attribute("data-field", "storage-estimate-unavailable").ok();
    util::append(&block, &origin_title());
    let p = util::create_element("p");
    p.set_attribute("style", theme::HINT).ok();
    util::set_text(&p, &why.explanation());
    util::append(&block, &p);
    block
}

fn origin_block(est: &OriginEstimate) -> Element {
    let block = util::create_element("div");
    block.set_attribute("style", CARD).ok();

    util::append(&block, &origin_title());

    let pct = if est.quota_bytes > 0.0 {
        format!(" ({:.1}%)", est.usage_bytes / est.quota_bytes * 100.0)
    } else {
        String::new()
    };
    util::append(
        &block,
        &stat_row(
            &crate::i18n::t("storage.used_quota", &[]),
            &format!(
                "{} / {}{pct}",
                format_bytes(est.usage_bytes),
                format_bytes(est.quota_bytes)
            ),
        ),
    );
    let persisted = match est.persisted {
        Some(true) => crate::i18n::t("storage.persisted_yes", &[]),
        Some(false) => crate::i18n::t("storage.persisted_no", &[]),
        None => crate::i18n::t("storage.persisted_unknown", &[]),
    };
    util::append(&block, &stat_row(&crate::i18n::t("storage.persisted", &[]), &persisted));
    block
}

/// The native system-backend store card. Distinct from the per-peer arms: B is
/// a separate desktop process with its own on-disk SQLite store, reached over
/// IPC. On-disk size shows even when B is stopped; the live counts don't.
fn backend_card(b: &BackendStoreView) -> Element {
    let card = util::create_element("div");
    card.set_attribute("style", CARD).ok();

    let title = util::create_element("div");
    title.set_attribute("style", "margin-bottom:6px;display:flex;align-items:center").ok();
    let name = util::create_element("span");
    name.set_attribute("style", "font-weight:bold;font-size:13px").ok();
    util::set_text(&name, &crate::i18n::t("storage.backend_native", &[]));
    util::append(&title, &name);
    let badge = util::create_element("span");
    badge.set_attribute("style", BADGE).ok();
    util::set_text(&badge, &crate::i18n::t("storage.native_sqlite", &[]));
    util::append(&title, &badge);
    util::append(&card, &title);

    let id = util::create_element("code");
    id.set_attribute("style", "font-size:12px;color:var(--text-muted,#c0c0c0)").ok();
    util::set_text(&id, &b.short_id);
    util::append(&card, &id);

    util::append(
        &card,
        &stat_row(
            &crate::i18n::t("storage.on_disk_sqlite", &[]),
            &b.sqlite_bytes
                .map(|n| format_bytes(n as f64))
                .unwrap_or_else(|| "—".to_string()),
        ),
    );

    // Live counts only exist while B is running; a stopped peer shows just the
    // on-disk size (honest — no live store to read).
    match (b.running, b.entity_count, b.path_count) {
        (true, Some(e), Some(p)) => {
            util::append(&card, &stat_row(&crate::i18n::t("storage.content_blobs", &[]), &e.to_string()));
            util::append(&card, &stat_row(&crate::i18n::t("storage.live_paths", &[]), &p.to_string()));
        }
        _ => {
            let note = util::create_element("div");
            note.set_attribute("style", theme::HINT).ok();
            util::set_text(&note, &crate::i18n::t("storage.backend_stopped", &[]));
            util::append(&card, &note);
        }
    }

    card
}

fn peer_card(peer: &PeerStorage) -> Element {
    let card = util::create_element("div");
    card.set_attribute("style", CARD).ok();

    // Title: short peer id + arm badge.
    let title = util::create_element("div");
    title.set_attribute("style", "margin-bottom:6px;display:flex;align-items:center").ok();
    let id = util::create_element("code");
    id.set_attribute("style", "font-size:12px;color:var(--text-muted,#c0c0c0)").ok();
    util::set_text(&id, &short_id(&peer.peer_id));
    util::append(&title, &id);
    let badge = util::create_element("span");
    badge.set_attribute("style", BADGE).ok();
    util::set_text(&badge, if peer.is_backend { "Worker / OPFS" } else { "Direct / IDB" }); // i18n-ignore — technical arm badges (OPFS/IDB)
    util::append(&title, &badge);
    util::append(&card, &title);

    // Headline stats.
    match peer.counts {
        crate::adapters::entity::peers::StoreCounts::Exact { entities, paths } => {
            util::append(&card, &stat_row(&crate::i18n::t("storage.content_blobs", &[]), &entities.to_string()));
            util::append(&card, &stat_row(&crate::i18n::t("storage.live_paths", &[]), &paths.to_string()));
        }
        // ⛔ Worker (`B-193`, AP83): one number, labelled as the mirror's.
        crate::adapters::entity::peers::StoreCounts::Mirrored { cached_paths } => {
            util::append(&card, &stat_row(&crate::i18n::t("storage.cached_paths", &[]), &cached_paths.to_string()));
        }
    }
    util::append(&card, &stat_row(&crate::i18n::t("storage.live_bytes", &[]), &format_bytes(peer.live_bytes as f64)));
    if let Some(orphans) = peer.approx_orphans() {
        util::append(
            &card,
            &stat_row_colored(
                &crate::i18n::t("storage.orphaned_blobs", &[]),
                &orphans.to_string(),
                if orphans > 0 { Some(crate::base::theme_tokens::STATUS_INFO) } else { None },
            ),
        );
    }
    util::append(
        &card,
        &stat_row_colored(
            &crate::i18n::t("storage.save_state_paths", &[]),
            &peer.save_state_paths.to_string(),
            if peer.save_state_paths > 0 { Some(crate::base::theme_tokens::STATUS_INFO) } else { None },
        ),
    );

    // Per-prefix breakdown (largest first).
    if peer.is_backend && peer.buckets.is_empty() {
        let note = util::create_element("div");
        note.set_attribute("style", theme::HINT).ok();
        util::set_text(&note, &crate::i18n::t("storage.no_breakdown", &[]));
        util::append(&card, &note);
    } else if !peer.buckets.is_empty() {
        let sub = util::create_element("div");
        sub.set_attribute("style", SUBHEAD).ok();
        util::set_text(&sub, &crate::i18n::t("storage.by_path", &[]));
        util::append(&card, &sub);

        let mut buckets: Vec<&_> = peer.buckets.iter().collect();
        buckets.sort_by(|a, b| b.count.cmp(&a.count).then(a.label.cmp(&b.label)));
        for b in buckets {
            util::append(
                &card,
                &stat_row(&format!("  {}/", b.label), &format!("{} · {}", b.count, format_bytes(b.bytes as f64))), // i18n-ignore — a path label, a count and a byte size
            );
        }
    }

    // What is using the space, in the File Manager's own words — and the way to
    // act on it, since this window only reads.
    if !peer.files.is_empty() {
        let sub = util::create_element("div");
        sub.set_attribute("style", SUBHEAD).ok();
        sub.set_attribute("data-field", "storage-files").ok();
        util::set_text(&sub, &crate::i18n::t("storage.by_file_place", &[]));
        util::append(&card, &sub);
        for f in &peer.files {
            let row = stat_row(
                &format!("  {}", crate::shell::dom::files::place_label(f.place)), // i18n-ignore — indentation before a localized label
                &format!("{} · {}", f.files, format_bytes(f.bytes as f64)), // i18n-ignore — a count and a byte size
            );
            row.set_attribute("data-place", f.place.key()).ok();
            row.set_attribute("data-bytes", &f.bytes.to_string()).ok();
            util::append(&card, &row);
        }
    }

    card
}

fn stat_row(label: &str, value: &str) -> Element {
    stat_row_colored(label, value, None)
}

fn stat_row_colored(label: &str, value: &str, value_color: Option<&str>) -> Element {
    let row = util::create_element("div");
    row.set_attribute("style", STAT_ROW).ok();
    let l = util::create_element("span");
    l.set_attribute("style", "color:var(--text-dim,#888)").ok();
    util::set_text(&l, label);
    util::append(&row, &l);
    let v = util::create_element("span");
    let style = match value_color {
        Some(c) => format!("font-variant-numeric:tabular-nums;color:{c}"),
        None => "font-variant-numeric:tabular-nums".to_string(),
    };
    v.set_attribute("style", &style).ok();
    util::set_text(&v, value);
    util::append(&row, &v);
    row
}

fn short_id(id: &str) -> String {
    if id.len() > 16 {
        format!("{}…{}", &id[..8], &id[id.len() - 6..])
    } else {
        id.to_string()
    }
}

/// Human-readable byte count (binary units).
fn format_bytes(bytes: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1.0 {
        return "0 B".to_string(); // i18n-ignore — byte unit, language-neutral
    }
    let mut value = bytes;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} B", value as u64) // i18n-ignore — byte unit, language-neutral
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_scales() {
        assert_eq!(format_bytes(0.0), "0 B");
        assert_eq!(format_bytes(512.0), "512 B");
        assert_eq!(format_bytes(1024.0), "1.0 KB");
        assert_eq!(format_bytes(1_572_864.0), "1.5 MB");
    }

    #[test]
    fn short_id_truncates_long_ids() {
        assert_eq!(short_id("abc"), "abc");
        let long = "0123456789abcdef0123456789";
        let s = short_id(long);
        assert!(s.contains('…'));
        assert!(s.starts_with("01234567"));
    }
}
