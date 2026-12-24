//! ⭐ **The notification centre's records, as this app uses them** (toolset model §6a–§6b, `B-392`). The record, where
//! it lives and how a second raise merges into it are the SDK's (`entity_sdk_notices::records`, re-exported here at
//! the old path): any front end and B read and write the same records. What is this app's alone stays here — the
//! bell's three modes (a setting of this app's, §6b item 1) and how many events the drop-down shows.

pub use entity_sdk_notices::records::*;

/// How many events the drop-down shows (§6b item 2: *"the most recent three"*).
pub const DROP_DOWN_EVENTS: usize = 3;

/// ⭐ **The bell's three modes** (§6b item 1). One setting; Settings and the drop-down's switch both write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BellMode {
    /// The number of new notifications (the default — what the bell did before there was a choice).
    #[default]
    Count,
    /// A mark that something is new; it does not change as more arrive.
    Dot,
    /// Nothing on the bell. Every notification is still listed.
    Mute,
}

impl BellMode {
    pub const ALL: [BellMode; 3] = [BellMode::Count, BellMode::Dot, BellMode::Mute];

    /// The stored and attribute form.
    pub fn key(self) -> &'static str {
        match self {
            BellMode::Count => "count", // i18n-ignore — stored key
            BellMode::Dot => "dot",     // i18n-ignore — stored key
            BellMode::Mute => "mute",   // i18n-ignore — stored key
        }
    }

    /// An unknown key is the default, so a value a newer build wrote reads as the bell everyone starts with.
    pub fn from_key(s: &str) -> BellMode {
        BellMode::ALL.into_iter().find(|m| m.key() == s).unwrap_or_default()
    }

    /// The i18n key of its label.
    pub fn label_key(self) -> &'static str {
        match self {
            BellMode::Count => "notice.bell.count",
            BellMode::Dot => "notice.bell.dot",
            BellMode::Mute => "notice.bell.mute",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_mode_defaults_to_count_and_an_unknown_key_reads_as_it() {
        assert_eq!(BellMode::default(), BellMode::Count);
        for m in BellMode::ALL {
            assert_eq!(BellMode::from_key(m.key()), m);
        }
        assert_eq!(BellMode::from_key("louder"), BellMode::Count);
    }
}
