//! **Keybinds** window DOM — every key the app binds, read from the one table
//! the listener matches against (`crate::shell::keyboard`), so this list cannot
//! say a key does something it does not.

use web_sys::Element;

use crate::shell::dom::components;
use crate::shell::dom::theme;
use crate::shell::dom::util;

pub fn render(container: &Element) {
    use crate::i18n::t;
    use crate::shell::keyboard::{chord, FIELDS, GLOBAL};
    util::clear_children(container);
    let card = util::create_element("div");
    card.set_attribute("style", theme::SECTION).ok();
    util::set_attr(&card, "data-field", "keyboard");
    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::HEADING).ok();
    util::set_text(&h2, &t("window.keybinds", &[]));
    util::append(&card, &h2);
    let mac = util::option_key_types();

    util::append(&card, &components::subheading(&t("keyboard.anywhere", &[])));
    let (table, body) = components::table(&[&t("keyboard.col.keys", &[]), &t("keyboard.col.does", &[])]);
    for b in GLOBAL {
        let row = components::tr(vec![components::td_mono(&chord(b, mac)), components::td_text(&t(b.what, &[]))]);
        util::set_attr(&row, "data-field", "keyboard-binding");
        util::append(&body, &row);
    }
    util::append(&card, &table);
    util::append(&card, &components::hint_line(&t("keyboard.app_focus", &[])));
    if mac {
        util::append(&card, &components::hint_line(&t("keyboard.option_types", &[])));
    }

    util::append(&card, &components::subheading(&t("keyboard.in_fields", &[])));
    let (table, body) = components::table(&[
        &t("keyboard.col.where", &[]),
        &t("keyboard.col.keys", &[]),
        &t("keyboard.col.does", &[]),
    ]);
    for f in FIELDS {
        util::append(
            &body,
            &components::tr(vec![
                components::td_text(&t(f.place, &[])),
                components::td_mono(f.keys),
                components::td_text(&t(f.what, &[])),
            ]),
        );
    }
    util::append(&card, &table);
    util::append(&card, &components::hint_line(&t("keyboard.app_keys", &[])));
    util::append(container, &card);
}
