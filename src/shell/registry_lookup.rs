//! What a person is told about finding a registry by its address (`B-412`).
//!
//! The op is [`crate::domain::content_site::named_site::registry_by_address`];
//! its two faces (the Registry Browser's *Look up*, the shell's `name lookup` /
//! `name pin <address>`) say its refusals in these words.

use crate::domain::content_site::named_site::LookupRefusal;

/// One sentence per refusal: each asks for something different (retype, try
/// later, ask whoever runs the address), so none may converge with another.
pub fn refusal_text(why: &LookupRefusal, asked: &str) -> String {
    let a = [("addr", asked)];
    match why {
        LookupRefusal::NotAnAddress => crate::i18n::t("registry.lookup_not_address", &[]),
        LookupRefusal::Unheard => crate::i18n::t("registry.lookup_unheard", &a),
        LookupRefusal::NoDocument => crate::i18n::t("registry.lookup_no_document", &a),
        LookupRefusal::Unreadable => crate::i18n::t("registry.lookup_unreadable", &a),
        LookupRefusal::NamesNoRegistry => crate::i18n::t("registry.lookup_names_none", &a),
        LookupRefusal::NotCanonical => crate::i18n::t("registry.pin_not_canonical", &[]),
        LookupRefusal::RootFailed(e) => {
            crate::i18n::t("registry.lookup_root_failed", &[("addr", asked), ("why", e)])
        }
    }
}

/// The address as said back: the origin asked, without `https://`.
pub fn shown_address(typed: &str) -> String {
    crate::domain::content_site::named_site::registry_origin_of(typed)
        .map(|o| o.trim_start_matches("https://").to_string())
        .unwrap_or_else(|_| typed.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_refusal_has_its_own_sentence_and_no_unfilled_slot() {
        let all = [
            LookupRefusal::NotAnAddress,
            LookupRefusal::Unheard,
            LookupRefusal::NoDocument,
            LookupRefusal::Unreadable,
            LookupRefusal::NamesNoRegistry,
            LookupRefusal::NotCanonical,
            LookupRefusal::RootFailed("withheld".into()),
        ];
        let texts: std::collections::BTreeSet<String> = all.iter().map(|r| refusal_text(r, "x.example")).collect();
        assert_eq!(texts.len(), all.len());
        assert!(texts.iter().all(|t| !t.contains('{')), "an unfilled placeholder: {texts:?}");
    }

    #[test]
    fn the_address_is_said_back_as_the_origin_asked() {
        assert_eq!(shown_address(" EntityChurchRegistry.org/apps "), "entitychurchregistry.org");
        assert_eq!(shown_address("http://localhost:8480"), "http://localhost:8480");
        assert_eq!(shown_address("not an address"), "not an address");
    }
}
