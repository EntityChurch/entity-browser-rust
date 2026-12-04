//! Boot classification — the explicit cold / warm / ephemeral signal.
//!
//! Before this module, "warmth" was implicit and inferred in five places
//! (does `entity_peers` localStorage hold a Frontend keypair? does
//! `workers/{pid}/` OPFS exist? which arm are we on?). The clobber bug was
//! precisely *treating a warm-durable boot as cold* and re-seeding defaults
//! over persisted state.
//!
//! The class is computed **once**, in `EntityApp::boot_load`
//! (`shell/app/boot.rs`), right after the durable session-config read, from
//! three facts:
//!
//! - **is the substrate durable** this session: Direct on IndexedDB (the
//!   default arm) and Worker on OPFS both are; the ephemeral fallback and a
//!   multi-tab secondary are not;
//! - **was a session config already persisted**: on a durable substrate this
//!   is what *returning* means. Not the keypair or the system seed, because the
//!   multi-tab election persists the seed before the constructor can look, so
//!   a seed-keyed class called a fresh IDB boot warm (fixed 2026-11-23);
//! - **was a keypair persisted**: used only off a durable substrate, where the
//!   tree is in memory and the identity is the one thing that returns.
//!
//! Ratified internal-only for now (decision #5): today it feeds the
//! `boot_load` log line. The decisions that need warmth read the same facts
//! directly (`durable_substrate`, `config_was_absent`). A first-run experience
//! (`B-65`, `B-109`) is the consumer it is shaped for.

pub mod boot_diagnostics;
// The pre-frame-loop boot surface — the observability half of boot audit B-1.
#[cfg(target_arch = "wasm32")]
pub mod boot_progress;

/// Which class of startup this is, from the three facts in the module doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootClass {
    /// First-ever launch on this profile: no persisted keypair existed, so
    /// one was just generated. The tree starts empty; seeding defaults is
    /// unconditionally correct (there is nothing to preserve).
    Cold,
    /// Returning launch with a durable tree: the substrate is durable
    /// (IndexedDB or OPFS) **and** a session config was already persisted.
    /// Persisted state is authoritative — defaults must be seeded *only if
    /// absent*.
    WarmDurable,
    /// Returning identity, ephemeral tree: a keypair was restored but this
    /// session's tree is in memory (the fallback when IndexedDB is
    /// unavailable), so it re-defaults every boot. Identity persists; the
    /// tree does not.
    WarmIdColdTree,
    /// Intentionally ephemeral: a multi-tab secondary or a Worker→Direct
    /// downgrade. Identity may be restored; the tree is empty on purpose.
    /// (Set by the caller that *knows* it downgraded; `classify` never
    /// returns this on its own.)
    ///
    /// Not yet constructed: `main.rs` already detects these postures via
    /// `BootStorageStatus` (multi-tab secondary / downgrade-to-Direct), but
    /// threading that into the boot class is deferred to the §2.3 / §2.4
    /// hardening step (session-restore + banner wiring, decision #5). The
    /// variant exists now so the vocabulary is complete and that wiring is a
    /// pure addition, not a re-shape.
    #[allow(dead_code)]
    Ephemeral,
}

impl BootClass {
    /// Classify a boot. On a durable substrate, *returning* means a session
    /// config was already persisted, and the keypair is not consulted. Off
    /// one, it means a keypair (a Frontend entry) existed before this boot
    /// generated one.
    ///
    /// Never returns [`BootClass::Ephemeral`] — that is a caller-known
    /// downgrade/multi-tab posture, applied on top.
    pub fn classify(
        durable_substrate: bool,
        config_was_absent: bool,
        had_persisted_keypair: bool,
    ) -> Self {
        match (durable_substrate, config_was_absent, had_persisted_keypair) {
            (true, true, _) => BootClass::Cold,
            (true, false, _) => BootClass::WarmDurable,
            (false, _, true) => BootClass::WarmIdColdTree,
            (false, _, false) => BootClass::Cold,
        }
    }

    /// First-ever launch (nothing persisted to preserve).
    pub fn is_cold(&self) -> bool {
        matches!(self, BootClass::Cold)
    }

    /// The tree is durable-authoritative this session — a returning boot
    /// whose persisted state must never be clobbered.
    pub fn tree_is_durable(&self) -> bool {
        matches!(self, BootClass::WarmDurable)
    }

    /// Stable label for structured logging.
    pub fn label(&self) -> &'static str {
        match self {
            BootClass::Cold => "cold",
            BootClass::WarmDurable => "warm-durable",
            BootClass::WarmIdColdTree => "warm-id/cold-tree",
            BootClass::Ephemeral => "ephemeral",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_covers_the_matrix() {
        // Durable substrate: the config decides, the keypair does not.
        assert_eq!(BootClass::classify(true, false, true), BootClass::WarmDurable);
        assert_eq!(BootClass::classify(true, false, false), BootClass::WarmDurable);
        // Ephemeral tree: the keypair is the only thing that returns.
        assert_eq!(BootClass::classify(false, true, true), BootClass::WarmIdColdTree);
        assert_eq!(BootClass::classify(false, true, false), BootClass::Cold);
    }

    /// The 2026-11-23 defect: on the default IndexedDB arm the multi-tab
    /// election persists the system seed before the constructor looks, so a
    /// seed-keyed class read a FRESH boot as warm. A fresh durable boot has
    /// no session config yet, and that alone makes it cold.
    #[test]
    fn a_fresh_durable_boot_with_a_persisted_seed_is_cold() {
        assert_eq!(BootClass::classify(true, true, true), BootClass::Cold);
    }

    #[test]
    fn durability_predicates() {
        assert!(BootClass::Cold.is_cold());
        assert!(!BootClass::WarmDurable.is_cold());
        assert!(BootClass::WarmDurable.tree_is_durable());
        assert!(!BootClass::WarmIdColdTree.tree_is_durable());
        assert!(!BootClass::Cold.tree_is_durable());
    }
}
