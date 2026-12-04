//! Key Manager DOM renderer — pure consumer of
//! [`KeyManagerOutput`](crate::shell::views::key_manager::output::KeyManagerOutput).

use crate::shell::dom::{components, util};
use crate::shell::views::key_manager::output::KeyManagerOutput;

use web_sys::Element;

pub fn render(container: &Element, output: &KeyManagerOutput) {
    let t = |k: &str| crate::i18n::t(k, &[]);
    let page = util::create_element("div");
    page.set_inner_html(&format!(
        "<div style='padding:12px'><h2 style='margin:0 0 4px'>{}</h2>\
         <p style='color:var(--text-dim, #888);margin:0 0 12px'>{}</p></div>",
        util::escape_html(&t("window.key_manager")),
        util::escape_html(&t("keymanager.subtitle")),
    ));
    let Some(body) = page.first_element_child() else { return };
    // S7/S9: the shared table — dense when there is room, cards on a phone.
    let (table, tbody) = components::table(&[&t("label.label"), &t("label.peer_id"), &t("label.role")]);
    for key in &output.keys {
        util::append(
            &tbody,
            &components::tr(vec![components::td_text(&key.label), components::td_mono(&key.peer_id), components::td_text(&key.role)]),
        );
    }
    util::append(&body, &table);
    util::append(container, &page);
}
