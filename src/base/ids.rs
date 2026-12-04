//! Identifiers and the handles that travel with them.

/// Unique identifier for a window instance (defined in `convention/`, which
/// keys window-state paths by it).
pub use entity_browser_convention::WindowId;

/// Repaint callback — call this to request a frame redraw. Produced only
/// on wasm (the render loop), but the type alias is defined for all
/// targets so app-tier code (e.g. the content-site resolver's late-bound
/// repaint cell) compiles + unit-tests natively.
pub type RepaintFn = std::rc::Rc<dyn Fn()>;

/// A peer id shortened for display: the first eight and last six characters.
pub fn short_pid(pid: &str) -> String {
    if pid.len() > 16 {
        format!("{}...{}", &pid[..8], &pid[pid.len()-6..])
    } else {
        pid.to_string()
    }
}
