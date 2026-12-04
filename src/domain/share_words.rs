//! **The words for `share`'s decisions.** App-side: `share` decides WHICH claim
//! a withdrawal may make, and is leaving the app (`DESIGN-2026-11-27-a` slice 4);
//! saying it, in the person's locale, stays here.

/// A withdrawal's [`Claim`](crate::domain::share::Claim), in words: the strongest
/// sentence the convention permits, shown verbatim. Here, not in `share`, because words are
/// the app's and `share` is leaving for `files-host`; the claim itself is decided
/// there (`share::WithdrawalNotice::claim`).
pub fn claim_words(claim: &crate::domain::share::Claim, name: &str) -> String {
    use crate::domain::share::Claim;
    use crate::i18n::t;
    match claim {
        Claim::Unlisted => t("share.unlisted", &[("name", name)]),
        Claim::AccessEnded => t("share.access_ended", &[("name", name)]),
        Claim::NoNewAccessFailed(why) => t("share.no_new_access_failed", &[("name", name), ("why", why)]),
        Claim::NoNewAccess => t("share.no_new_access", &[("name", name)]),
        Claim::NotApplied(why) => t("share.not_applied", &[("name", name), ("why", why)]),
        Claim::Applying => t("share.applying", &[("name", name)]),
    }
}
