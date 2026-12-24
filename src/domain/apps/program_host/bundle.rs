//! The programs this app embeds, over the SDK's bundle format.
//!
//! The format — parse, and per-entity hash verification against the Rust canonical encoder —
//! is `entity_sdk_program::bundle` (`B-345` slice 3), re-exported here at its old path. What
//! stays is this app's choice of programs: [`EMBEDDED_PROGRAMS`], the fixtures under
//! `assets/programs/` (`make program-fixtures`), and the tests that hold each fixture to the
//! format.

pub use entity_sdk_program::bundle::*;

/// One embedded program fixture. `key` doubles as the roster identity and
/// the e2e hook; `json` is the raw bundle file. `name`/`glyph`/`description`
/// are the launcher-grid presentation (the descriptor carries no program-level
/// display name), so the Programs window has a single source of truth.
pub struct EmbeddedProgram {
    pub key: &'static str,
    pub json: &'static str,
    /// Display name for the launcher tile.
    pub name: &'static str,
    /// Launcher-card emoji (empty = letter fallback).
    pub glyph: &'static str,
    /// One-line tile subtitle.
    pub description: &'static str,
}

/// The three POC programs, embedded at build time. Regenerate with
/// `make program-fixtures` (requires the sibling Go checkouts).
pub const EMBEDDED_PROGRAMS: &[EmbeddedProgram] = &[
    EmbeddedProgram {
        key: "life",
        json: include_str!("../../../../assets/programs/life.json"),
        name: "Life",
        glyph: "🧬",
        description: "Conway's Game of Life — a cellular-automaton compute program.",
    },
    EmbeddedProgram {
        // A SEPARATE program from `life`, not a mode of it — root
        // `app/life-edit`, its own state shape (cursor/gen/pkeys/paused) and
        // its own step. Both ship: the plain one is the automaton, this one is
        // the automaton you can steer.
        //
        // It is also the first embedded program to exercise the **standard
        // controller** end to end — four axis bits and three action bits with
        // declared roles, glyphs and behaviours (`controls.rs`). `life` and
        // `snake` bind no key-set at all and `asteroids` predates the roles, so
        // before this the role parser had unit tests and no authored program
        // that used it.
        key: "life-edit",
        json: include_str!("../../../../assets/programs/life-edit.json"),
        name: "Interactive Life",
        glyph: "🧫",
        description: "Conway's Life you can steer — move the cursor, toggle cells, \
                      regenerate the soup, pause. A compute program driven by the \
                      standard controller.",
    },
    EmbeddedProgram {
        key: "snake",
        json: include_str!("../../../../assets/programs/snake.json"),
        name: "Snake",
        glyph: "🐍",
        description: "Snake — arrow keys steer; a direction-input compute program.",
    },
    EmbeddedProgram {
        key: "asteroids",
        json: include_str!("../../../../assets/programs/asteroids.json"),
        name: "Asteroids",
        glyph: "🚀",
        description: "Asteroids — arrows steer, Space fires; a vector-display compute program.",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_embedded_bundles() {
        for p in EMBEDDED_PROGRAMS {
            let b = Bundle::parse(p.json).expect(p.key);
            assert_eq!(b.program, p.key);
            assert!(!b.entities.is_empty(), "{}: no entities", p.key);
            assert!(!b.oracle.is_empty(), "{}: no oracle", p.key);
            assert!(
                b.entities.iter().any(|e| e.path == b.descriptor_path),
                "{}: descriptor entity missing from bundle",
                p.key
            );
        }
    }

    /// The cross-impl canonical-encoding gate: every authored entity's
    /// content hash must recompute identically under the Rust encoder.
    #[test]
    fn all_embedded_entities_hash_verify() {
        for p in EMBEDDED_PROGRAMS {
            let b = Bundle::parse(p.json).expect(p.key);
            let ents = b.verified_entities().expect(p.key);
            assert_eq!(ents.len(), b.entities.len());
        }
    }

    /// Corruption must be refused loudly, per entity.
    #[test]
    fn corrupted_entity_is_refused() {
        let b = Bundle::parse(EMBEDDED_PROGRAMS[0].json).unwrap();
        let mut bad = b.clone();
        bad.entities[0].data[0] ^= 0x01;
        let err = bad.verified_entities().unwrap_err();
        assert!(err.contains("cross-impl content-hash mismatch"), "{err}");
    }
}
