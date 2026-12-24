//! `descriptor`'s tests over the embedded programs. The descriptor decoder moved to
//! `entity_sdk_program` (`B-345` slice 3); the fixtures it is checked against are this app's
//! (`bundle::EMBEDDED_PROGRAMS`), so these tests stay beside them. Bodies unchanged.

use crate::domain::apps::program_host::bundle::{Bundle, EMBEDDED_PROGRAMS};
use entity_sdk_program::descriptor::*;

fn descriptor_of(key: &str) -> ProgramDescriptor {
    let p = EMBEDDED_PROGRAMS.iter().find(|p| p.key == key).unwrap();
    let b = Bundle::parse(p.json).unwrap();
    let ents = b.verified_entities().unwrap();
    let (_, ent) = ents
        .iter()
        .find(|(path, _)| *path == b.descriptor_path)
        .expect("descriptor entity present");
    ProgramDescriptor::decode(ent).expect(key)
}

#[test]
fn life_descriptor_decodes_and_admits_on_display_list() {
    // Life was rebound text → display-list (a filled grid of cell quads) —
    // RESPONSE-DISPLAY-RENDERING-AND-TEXT-REBIND. In a GUI host `text` is a
    // `<pre>` terminal; a grid is display-list `render:fill`.
    let d = descriptor_of("life");
    assert_eq!(d.state_path, "app/life/state");
    assert_eq!(d.tick.mode, TICK_CLOCK_DRIVEN);
    assert_eq!(d.tick.rate_hint, 6);
    assert!(d.input_ports.is_empty());
    let disp = d.display_port().expect("display port");
    assert_eq!(disp.shape, SHAPE_DISPLAY_LIST);
    assert!(disp.source.is_some(), "display is a projection");
    // The filled-grid presentation contract: fill intent + a world bound.
    assert_eq!(
        crate::domain::apps::program_host::descriptor::scene_text(disp.scene.as_ref(), "render"),
        Some("fill")
    );
    assert_eq!(
        crate::domain::apps::program_host::descriptor::scene_u64(disp.scene.as_ref(), "bounds"),
        Some(16)
    );
    // Life now binds TWO display shapes: the display-list board AND the
    // `text` status readout. A host with only one is refused — text-only
    // can't draw the board, display-list-only can't caption the status.
    assert!(d.admit(&[SHAPE_TEXT]).is_err());
    assert!(d.admit(&[SHAPE_DISPLAY_LIST]).is_err());
    d.admit(&[SHAPE_DISPLAY_LIST, SHAPE_TEXT]).expect("admits with board + status");
}

#[test]
fn snake_needs_direction_driver() {
    let d = descriptor_of("snake");
    assert_eq!(d.input_ports.len(), 1);
    assert_eq!(d.input_ports[0].shape, SHAPE_DIRECTION);
    assert!(d.input_ports[0].initial.is_some(), "F-E1 seed");
    // Snake's display is now display-list (rebound from text) plus a `text`
    // status readout; its input is still direction. A host missing the
    // direction driver refuses it, with the shape named.
    let err = d.admit(&[SHAPE_DISPLAY_LIST, SHAPE_TEXT]).unwrap_err();
    assert!(err.contains("direction"), "{err}");
    d.admit(&[SHAPE_DISPLAY_LIST, SHAPE_TEXT, SHAPE_DIRECTION]).expect("admits");
}

#[test]
fn asteroids_binds_display_list_and_key_set() {
    let d = descriptor_of("asteroids");
    let disp = d.display_port().unwrap();
    assert_eq!(disp.shape, SHAPE_DISPLAY_LIST);
    assert_eq!(scene_bool(disp.scene.as_ref(), "wrap"), Some(true));
    assert_eq!(scene_u64(disp.scene.as_ref(), "bounds"), Some(65536));
    assert_eq!(d.input_ports[0].shape, SHAPE_KEY_SET);
    assert_eq!(d.tick.rate_hint, 12);
    // The nested keymap scene must survive decode (the Go interface-
    // keyed map trap).
    let scene = d.input_ports[0].scene.as_ref().expect("keymap scene");
    assert!(scene.as_map().is_some());
}

#[test]
fn admission_refuses_unsupported_shape_with_reason() {
    let d = descriptor_of("asteroids");
    let err = d.admit(&[SHAPE_TEXT, SHAPE_DIRECTION]).unwrap_err();
    assert!(err.contains("key-set") || err.contains("display-list"), "{err}");
}

/// Every POC program declares a program-owned `status` readout (shape
/// `text`, RESPONSE-PROGRAM-CHROME-STATUS-AND-RESET) that the host captions
/// blind. It shares the `display` role with the board, so `display_port`
/// must still return the BOARD and `status_port` the readout — the by-name,
/// not by-order, split.
#[test]
fn programs_declare_a_text_status_port_distinct_from_display() {
    for key in ["life", "snake", "asteroids"] {
        let d = descriptor_of(key);
        let status = d.status_port().unwrap_or_else(|| panic!("{key}: status port"));
        assert_eq!(status.name, STATUS_PORT_NAME);
        assert_eq!(status.shape, SHAPE_TEXT, "{key}: status is a text line");
        assert_eq!(status.type_ref, "app/shape/text-frame", "{key}");
        assert!(status.source.is_some(), "{key}: status is a projection");
        // The board is still found, and it is NOT the status port.
        let disp = d.display_port().unwrap_or_else(|| panic!("{key}: display port"));
        assert_ne!(disp.name, STATUS_PORT_NAME, "{key}: board != status");
        assert_eq!(disp.shape, SHAPE_DISPLAY_LIST, "{key}: board is display-list");
        // The status shape is in the L5 host's supported set, so admission
        // still passes (text is a driven display shape).
        d.admit(&[SHAPE_DISPLAY_LIST, SHAPE_TEXT, SHAPE_DIRECTION, SHAPE_KEY_SET])
            .unwrap_or_else(|e| panic!("{key}: admits with status port: {e}"));
    }
}
